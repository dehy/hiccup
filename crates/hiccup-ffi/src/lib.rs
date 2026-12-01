// SPDX-License-Identifier: AGPL-3.0-or-later

//! The Hiccup core for Swift and C#, through UniFFI (ADR 0007).
//!
//! [`Hiccup`] is an instance: each control API method is an async function
//! on it, named after the method (`history.list` is `history_list`), over the
//! same types. Events reach an [`EventListener`]. A call is cancelled by
//! dropping it (a cancelled Swift `Task`). C# cannot cancel a call yet
//! (ADR 0008).

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use hiccup_control::api::{
    EventsLagged, ExchangeRequestEvent, ExchangeResponseEvent, ForwardAllResult, ForwardParams,
    HistoryItem, HistoryListParams, HistoryPage, HistoryRecordedEvent, InstanceInfo,
    InterceptResolvedEvent, InterceptSettingsParams, InterceptStatus, MessageKind,
    MessageParseParams, MessageView, PendingItem, PendingSummary, ProxyStartParams,
    ProxyStartResult, ProxyStatus, RepeaterHistoryPage, RepeaterHistoryParams, RepeaterNewParams,
    RepeaterSendItem, RepeaterSent, RepeaterTab, RepeaterTabs, RepeaterUpdateParams,
    ScopeRuleParams, ScopeRules, ScopeTestResult, notification,
};
use hiccup_control::{Handler, Registry, RpcError};
use hiccup_core::Instance;
use tokio::io::AsyncWriteExt;
use tokio::sync::broadcast::error::RecvError;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

uniffi::setup_scaffolding!();

/// Why a call failed: the control API's error.
#[derive(Debug, uniffi::Error)]
pub enum HiccupError {
    /// See the method's errors in `docs/control-api.md`.
    Failed {
        /// The JSON-RPC error code, e.g. -32602 for invalid parameters.
        code: i64,
        /// A sentence for humans.
        message: String,
    },
}

impl std::fmt::Display for HiccupError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self::Failed { message, .. } = self;
        f.write_str(message)
    }
}

impl std::error::Error for HiccupError {}

impl From<RpcError> for HiccupError {
    fn from(e: RpcError) -> Self {
        Self::Failed {
            code: e.code,
            message: e.message,
        }
    }
}

/// Something that happened in the instance: the control API's notifications.
#[derive(Debug, uniffi::Enum)]
pub enum Event {
    /// `instance.stopping`.
    InstanceStopping,
    /// `exchange.request`.
    ExchangeRequest {
        /// Its payload.
        event: ExchangeRequestEvent,
    },
    /// `exchange.response`.
    ExchangeResponse {
        /// Its payload.
        event: ExchangeResponseEvent,
    },
    /// `history.recorded`.
    HistoryRecorded {
        /// Its payload.
        event: HistoryRecordedEvent,
    },
    /// `intercept.pending`.
    InterceptPending {
        /// Its payload.
        event: PendingSummary,
    },
    /// `intercept.resolved`.
    InterceptResolved {
        /// Its payload.
        event: InterceptResolvedEvent,
    },
    /// `proxy.state`.
    ProxyState {
        /// Its payload.
        event: ProxyStatus,
    },
    /// `events.lagged`: the listener fell behind and missed events. List
    /// again what the view shows (ADR 0007).
    Lagged {
        /// Its payload.
        event: EventsLagged,
    },
}

impl Event {
    /// The typed event for a notification; `None` for one this build does
    /// not know (a client ignores those).
    fn from_notification(method: &str, params: serde_json::Value) -> Option<Self> {
        fn typed<T: serde::de::DeserializeOwned>(params: serde_json::Value) -> Option<T> {
            serde_json::from_value(params).ok()
        }
        Some(match method {
            notification::INSTANCE_STOPPING => Self::InstanceStopping,
            notification::EXCHANGE_REQUEST => Self::ExchangeRequest {
                event: typed(params)?,
            },
            notification::EXCHANGE_RESPONSE => Self::ExchangeResponse {
                event: typed(params)?,
            },
            notification::HISTORY_RECORDED => Self::HistoryRecorded {
                event: typed(params)?,
            },
            notification::INTERCEPT_PENDING => Self::InterceptPending {
                event: typed(params)?,
            },
            notification::INTERCEPT_RESOLVED => Self::InterceptResolved {
                event: typed(params)?,
            },
            notification::PROXY_STATE => Self::ProxyState {
                event: typed(params)?,
            },
            _ => return None,
        })
    }
}

/// Receives events, on a thread of the core: move them to the UI thread.
#[uniffi::export(with_foreign)]
pub trait EventListener: Send + Sync {
    /// One event.
    fn on_event(&self, event: Event);
}

/// Events flow to a listener until this is dropped or cancelled.
#[derive(uniffi::Object)]
pub struct Subscription(JoinHandle<()>);

#[uniffi::export]
impl Subscription {
    /// Stops the events.
    pub fn cancel(&self) {
        self.0.abort();
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// A task on the core's runtime, aborted if its caller stops waiting.
struct Spawned<T>(JoinHandle<T>);

impl<T> Future for Spawned<T> {
    type Output = Result<T, HiccupError>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        Pin::new(&mut self.0).poll(cx).map(|done| {
            done.map_err(|e| HiccupError::Failed {
                code: hiccup_control::ErrorCode::InternalError as i64,
                message: format!("the core failed: {e}"),
            })
        })
    }
}

impl<T> Drop for Spawned<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Where Hiccup keeps its data (the CA): `HICCUP_DATA_DIR`, else `hiccup` in
/// the per-user data directory, as for the CLI, so that the app and the CLI
/// share one CA.
#[uniffi::export]
#[must_use]
pub fn default_data_dir() -> Option<String> {
    std::env::var_os("HICCUP_DATA_DIR")
        .map(PathBuf::from)
        .or_else(|| dirs::data_dir().map(|d| d.join("hiccup")))
        .map(|d| d.display().to_string())
}

/// `request` (a recorded request, head and body) as a `curl` command for
/// bash or zsh, sending it to `upstream` (`host:port`), over TLS if `tls`:
/// "copy as curl", as `hiccup history show --curl` prints it. curl rebuilds
/// the request, so its bytes may differ.
///
/// # Errors
///
/// Fails if curl cannot send the request (an incomplete head, a NUL byte).
#[uniffi::export]
pub fn curl_command(request: Vec<u8>, tls: bool, upstream: String) -> Result<String, HiccupError> {
    hiccup_core::curl::command(&request, tls, &upstream).map_err(|message| HiccupError::Failed {
        code: hiccup_control::ErrorCode::InvalidParams as i64,
        message,
    })
}

/// What a [`TextSpan`] of a message's text is, for highlighting.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum SpanKind {
    /// A request's method.
    Method,
    /// A request's target.
    Target,
    /// The HTTP version.
    Version,
    /// A response's status code.
    Status,
    /// A response's reason phrase.
    Reason,
    /// A header's name.
    HeaderName,
    /// A header's value.
    HeaderValue,
    /// Bytes after the message.
    Extra,
    /// Something unusual, as `message.parse` reports it.
    Anomaly,
    /// A `\xHH` or `\\` escape.
    Escape,
}

/// What a newline stands for in a message's body (ADR 0009).
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Newline {
    /// CRLF.
    Crlf,
    /// LF.
    Lf,
}

/// A span of a message's text, in UTF-16 code units.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct TextSpan {
    /// Its first unit.
    pub start: u32,
    /// One past its last unit.
    pub end: u32,
    /// What it is.
    pub kind: SpanKind,
}

/// A header's name and value, as text.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct HeaderText {
    /// The name, verbatim.
    pub name: String,
    /// The value.
    pub value: String,
}

/// A message as editable text, with its parts located in it.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct MessageText {
    /// The text: CRLF is a newline, and what text cannot hold is `\xHH`
    /// (a backslash is `\\`). [`message_bytes`] gives the bytes back.
    pub text: String,
    /// What a newline stands for in the body: give it back to
    /// [`message_bytes`] with the text.
    pub body_newline: Newline,
    /// Its parts, anomalies and escapes.
    pub spans: Vec<TextSpan>,
    /// Each header, in order.
    pub headers: Vec<HeaderText>,
}

/// `raw` as editable text, for the message viewer and editor.
#[uniffi::export]
#[must_use]
pub fn message_text(raw: Vec<u8>, kind: MessageKind) -> MessageText {
    use hiccup_core::text::SpanKind as K;
    let m = hiccup_core::text::message(&raw, kind);
    MessageText {
        text: m.text,
        body_newline: match m.body_newline {
            hiccup_core::text::Newline::Crlf => Newline::Crlf,
            hiccup_core::text::Newline::Lf => Newline::Lf,
        },
        spans: m
            .spans
            .into_iter()
            .map(|s| TextSpan {
                start: s.start,
                end: s.end,
                kind: match s.kind {
                    K::Method => SpanKind::Method,
                    K::Target => SpanKind::Target,
                    K::Version => SpanKind::Version,
                    K::Status => SpanKind::Status,
                    K::Reason => SpanKind::Reason,
                    K::HeaderName => SpanKind::HeaderName,
                    K::HeaderValue => SpanKind::HeaderValue,
                    K::Extra => SpanKind::Extra,
                    K::Anomaly => SpanKind::Anomaly,
                    K::Escape => SpanKind::Escape,
                },
            })
            .collect(),
        headers: m
            .headers
            .into_iter()
            .map(|(name, value)| HeaderText { name, value })
            .collect(),
    }
}

/// The bytes the text of [`message_text`] stands for, as edited: a newline is
/// CRLF in the head and `body_newline` in the body, `\xHH` is that byte, `\\`
/// a backslash.
#[uniffi::export]
#[must_use]
pub fn message_bytes(text: String, body_newline: Newline) -> Vec<u8> {
    let newline = match body_newline {
        Newline::Crlf => hiccup_core::text::Newline::Crlf,
        Newline::Lf => hiccup_core::text::Newline::Lf,
    };
    hiccup_core::text::decode(&text, newline)
}

/// `raw` with its `Content-Length` set to the length of its body (or one
/// added), every other byte as it was: the opt-in helper of the message
/// editor (ADR 0003). Unchanged if it is right, chunked or incomplete.
#[uniffi::export]
#[must_use]
pub fn update_content_length(raw: Vec<u8>, kind: MessageKind) -> Vec<u8> {
    hiccup_core::edit::update_content_length(&raw, kind)
}

/// `raw` as a hex dump: offset, 16 bytes in hex, then the printable ASCII.
#[uniffi::export]
#[must_use]
pub fn hex_dump(raw: Vec<u8>) -> String {
    hiccup_core::text::hex_dump(&raw)
}

/// A Hiccup instance in this process, with its own runtime: the UI thread
/// never runs the core.
#[derive(uniffi::Object)]
pub struct Hiccup {
    instance: Arc<Instance>,
    runtime: Option<tokio::runtime::Runtime>,
    /// Stops the control server started by [`Hiccup::serve`].
    serving: std::sync::Mutex<Option<CancellationToken>>,
}

impl Drop for Hiccup {
    fn drop(&mut self) {
        // The last reference may go on one of the runtime's own threads.
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

impl Hiccup {
    /// Runs `f` on the core's runtime with the instance.
    fn run<T, F, Fut>(&self, f: F) -> Spawned<T>
    where
        T: Send + 'static,
        F: FnOnce(Arc<Instance>) -> Fut,
        Fut: Future<Output = T> + Send + 'static,
    {
        let runtime = self.runtime.as_ref().expect("running until dropped");
        Spawned(runtime.spawn(f(self.instance.clone())))
    }
}

/// The control API, one function per method. See `docs/control-api.md` for
/// what each does and how it fails.
#[uniffi::export]
impl Hiccup {
    /// An instance named `name`, keeping its data (the CA) in `data_dir`,
    /// and recording history in the project file `project` if given.
    ///
    /// # Errors
    ///
    /// Fails if the runtime cannot start or the project cannot be opened.
    #[uniffi::constructor]
    pub fn new(
        name: String,
        data_dir: String,
        project: Option<String>,
    ) -> Result<Arc<Self>, HiccupError> {
        let failed = |message: String| HiccupError::Failed {
            code: hiccup_control::ErrorCode::Failed as i64,
            message,
        };
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_name("hiccup-core")
            .build()
            .map_err(|e| failed(format!("cannot start the runtime: {e}")))?;
        let instance = Instance::new(name, PathBuf::from(data_dir));
        if let Some(project) = project {
            instance
                .open_project(&PathBuf::from(project))
                .map_err(failed)?;
        }
        Ok(Arc::new(Self {
            instance,
            runtime: Some(runtime),
            serving: std::sync::Mutex::default(),
        }))
    }

    /// Registers the instance under its name and serves the control API,
    /// so that the CLI drives it (ADR 0004), until [`close`](Self::close) or
    /// `instance.shutdown`. `runtime_dir` is the registry, by default the
    /// CLI's.
    ///
    /// # Errors
    ///
    /// Fails if the name is invalid or taken, or the registry is unusable.
    pub async fn serve(&self, runtime_dir: Option<String>) -> Result<(), HiccupError> {
        let failed = |message: String| HiccupError::Failed {
            code: hiccup_control::ErrorCode::Failed as i64,
            message,
        };
        let dir = runtime_dir
            .map(PathBuf::from)
            .or_else(Registry::default_dir)
            .ok_or_else(|| failed("cannot determine the runtime directory".to_owned()))?;
        let stop = self.instance.shutdown_token().child_token();
        *self.serving.lock().expect("not poisoned") = Some(stop.clone());
        let name = self.instance.instance_info().await.name;
        let instance = self.instance.clone();
        self.run(|_| async move {
            let mut registration = Registry::new(dir)
                .register(&name)
                .await
                .map_err(|e| failed(e.to_string()))?;
            let handler: Arc<dyn Handler> = instance.clone();
            let notifier = instance.notifier();
            // Serve in the background: the registration lives as long.
            tokio::spawn(async move {
                let _ = hiccup_control::serve(&mut registration, handler, notifier, stop).await;
            });
            Ok(())
        })
        .await?
    }

    /// Returns once the instance is asked to stop, e.g. by `hiccup instance
    /// stop`: the app then calls [`close`](Self::close) and quits.
    ///
    /// # Errors
    ///
    /// Fails only if the core does.
    pub async fn stopped(&self) -> Result<(), HiccupError> {
        let token = self.instance.shutdown_token();
        self.run(|_| async move { token.cancelled().await }).await
    }

    /// Sends every event to `listener` until the subscription is dropped.
    pub fn subscribe(&self, listener: Arc<dyn EventListener>) -> Arc<Subscription> {
        let mut events = self.instance.notifier().subscribe();
        let runtime = self.runtime.as_ref().expect("running until dropped");
        Arc::new(Subscription(runtime.spawn(async move {
            loop {
                match events.recv().await {
                    Ok(n) => {
                        if let Some(event) = Event::from_notification(&n.method, n.params) {
                            listener.on_event(event);
                        }
                    }
                    Err(RecvError::Lagged(missed)) => listener.on_event(Event::Lagged {
                        event: EventsLagged { missed },
                    }),
                    Err(RecvError::Closed) => return,
                }
            }
        })))
    }

    /// Stops the proxy and writes what it recorded: call it before quitting.
    ///
    /// # Errors
    ///
    /// Fails only if the core does.
    pub async fn close(&self) -> Result<(), HiccupError> {
        if let Some(stop) = self.serving.lock().expect("not poisoned").take() {
            stop.cancel();
        }
        self.run(|i| async move { i.shutdown().await }).await
    }

    /// `instance.info`.
    ///
    /// # Errors
    ///
    /// Fails only if the core does.
    pub async fn instance_info(&self) -> Result<InstanceInfo, HiccupError> {
        self.run(|i| async move { i.instance_info().await }).await
    }

    /// `instance.shutdown`.
    ///
    /// # Errors
    ///
    /// Fails only if the core does.
    pub async fn instance_shutdown(&self) -> Result<(), HiccupError> {
        self.run(|i| async move { i.instance_shutdown().await })
            .await
    }

    /// `proxy.start`.
    ///
    /// # Errors
    ///
    /// See the method.
    pub async fn proxy_start(
        &self,
        params: ProxyStartParams,
    ) -> Result<ProxyStartResult, HiccupError> {
        Ok(self
            .run(|i| async move { i.proxy_start(params).await })
            .await??)
    }

    /// `proxy.stop`.
    ///
    /// # Errors
    ///
    /// See the method.
    pub async fn proxy_stop(&self) -> Result<ProxyStatus, HiccupError> {
        Ok(self.run(|i| async move { i.proxy_stop().await }).await??)
    }

    /// `proxy.status`.
    ///
    /// # Errors
    ///
    /// Fails only if the core does.
    pub async fn proxy_status(&self) -> Result<ProxyStatus, HiccupError> {
        self.run(|i| async move { i.proxy_status().await }).await
    }

    /// `intercept.status`.
    ///
    /// # Errors
    ///
    /// Fails only if the core does.
    pub async fn intercept_status(&self) -> Result<InterceptStatus, HiccupError> {
        self.run(|i| async move { i.intercept_status().await })
            .await
    }

    /// `intercept.set`.
    ///
    /// # Errors
    ///
    /// See the method.
    pub async fn intercept_set(
        &self,
        params: InterceptSettingsParams,
    ) -> Result<InterceptStatus, HiccupError> {
        Ok(self
            .run(|i| async move { i.intercept_set(params).await })
            .await??)
    }

    /// `intercept.list`.
    ///
    /// # Errors
    ///
    /// Fails only if the core does.
    pub async fn intercept_list(&self) -> Result<Vec<PendingSummary>, HiccupError> {
        self.run(|i| async move { i.intercept_list().await }).await
    }

    /// `intercept.show`.
    ///
    /// # Errors
    ///
    /// See the method.
    pub async fn intercept_show(&self, id: u64) -> Result<PendingItem, HiccupError> {
        Ok(self
            .run(move |i| async move { i.intercept_show(id).await })
            .await??)
    }

    /// `intercept.forward`.
    ///
    /// # Errors
    ///
    /// See the method.
    pub async fn intercept_forward(&self, params: ForwardParams) -> Result<(), HiccupError> {
        Ok(self
            .run(|i| async move { i.intercept_forward(params).await })
            .await??)
    }

    /// `intercept.drop`.
    ///
    /// # Errors
    ///
    /// See the method.
    pub async fn intercept_drop(&self, id: u64) -> Result<(), HiccupError> {
        Ok(self
            .run(move |i| async move { i.intercept_drop(id).await })
            .await??)
    }

    /// `intercept.forward_all`.
    ///
    /// # Errors
    ///
    /// Fails only if the core does.
    pub async fn intercept_forward_all(&self) -> Result<ForwardAllResult, HiccupError> {
        self.run(|i| async move { i.intercept_forward_all().await })
            .await
    }

    /// `scope.list`.
    ///
    /// # Errors
    ///
    /// Fails only if the core does.
    pub async fn scope_list(&self) -> Result<ScopeRules, HiccupError> {
        self.run(|i| async move { i.scope_list().await }).await
    }

    /// `scope.add`.
    ///
    /// # Errors
    ///
    /// See the method.
    pub async fn scope_add(&self, params: ScopeRuleParams) -> Result<ScopeRules, HiccupError> {
        Ok(self
            .run(|i| async move { i.scope_add(params).await })
            .await??)
    }

    /// `scope.remove`.
    ///
    /// # Errors
    ///
    /// See the method.
    pub async fn scope_remove(&self, index: u64) -> Result<ScopeRules, HiccupError> {
        Ok(self
            .run(move |i| async move { i.scope_remove(index).await })
            .await??)
    }

    /// `scope.test`.
    ///
    /// # Errors
    ///
    /// See the method.
    pub async fn scope_test(&self, url: String) -> Result<ScopeTestResult, HiccupError> {
        Ok(self
            .run(|i| async move { i.scope_test(&url).await })
            .await??)
    }

    /// `history.list`.
    ///
    /// # Errors
    ///
    /// See the method.
    pub async fn history_list(
        &self,
        params: HistoryListParams,
    ) -> Result<HistoryPage, HiccupError> {
        Ok(self
            .run(|i| async move { i.history_list(params).await })
            .await??)
    }

    /// `history.show`.
    ///
    /// # Errors
    ///
    /// See the method.
    pub async fn history_show(&self, id: u64) -> Result<HistoryItem, HiccupError> {
        Ok(self
            .run(move |i| async move { i.history_show(id).await })
            .await??)
    }

    /// Writes every exchange matching `params` to the file `path`, newest
    /// first, one JSON object per line: what `hiccup history export` writes.
    /// The file is readable by its owner only, as it holds credentials.
    /// Returns how many exchanges were written.
    ///
    /// # Errors
    ///
    /// Fails if the file cannot be written, or as `history.list` does.
    pub async fn history_export(
        &self,
        params: HistoryListParams,
        path: String,
    ) -> Result<u64, HiccupError> {
        self.run(move |i| async move {
            let failed = |e: std::io::Error| HiccupError::Failed {
                code: hiccup_control::ErrorCode::Failed as i64,
                message: format!("cannot write {path}: {e}"),
            };
            let mut file = tokio::fs::OpenOptions::new();
            file.write(true).create(true).truncate(true);
            #[cfg(unix)]
            file.mode(0o600);
            let mut out = tokio::io::BufWriter::new(file.open(&path).await.map_err(failed)?);
            let mut page = HistoryListParams {
                limit: Some(1000),
                ..params
            };
            let mut count = 0;
            loop {
                let items = i.history_list(page.clone()).await?.items;
                let Some(last) = items.last() else { break };
                page.before = Some(last.id);
                for summary in &items {
                    let item = i.history_show(summary.id).await?;
                    let mut line = serde_json::to_vec(&item)
                        .map_err(std::io::Error::from)
                        .map_err(failed)?;
                    line.push(b'\n');
                    out.write_all(&line).await.map_err(failed)?;
                    count += 1;
                }
            }
            out.flush().await.map_err(failed)?;
            Ok(count)
        })
        .await?
    }

    /// `message.parse`.
    ///
    /// # Errors
    ///
    /// See the method.
    pub async fn message_parse(
        &self,
        params: MessageParseParams,
    ) -> Result<MessageView, HiccupError> {
        Ok(self
            .run(|i| async move { i.message_parse(params).await })
            .await??)
    }

    /// `repeater.list`.
    ///
    /// # Errors
    ///
    /// See the method.
    pub async fn repeater_list(&self) -> Result<RepeaterTabs, HiccupError> {
        Ok(self
            .run(|i| async move { i.repeater_list().await })
            .await??)
    }

    /// `repeater.new`.
    ///
    /// # Errors
    ///
    /// See the method.
    pub async fn repeater_new(
        &self,
        params: RepeaterNewParams,
    ) -> Result<RepeaterTab, HiccupError> {
        Ok(self
            .run(|i| async move { i.repeater_new(params).await })
            .await??)
    }

    /// `repeater.show`.
    ///
    /// # Errors
    ///
    /// See the method.
    pub async fn repeater_show(&self, id: u64) -> Result<RepeaterTab, HiccupError> {
        Ok(self
            .run(move |i| async move { i.repeater_show(id).await })
            .await??)
    }

    /// `repeater.update`.
    ///
    /// # Errors
    ///
    /// See the method.
    pub async fn repeater_update(
        &self,
        params: RepeaterUpdateParams,
    ) -> Result<RepeaterTab, HiccupError> {
        Ok(self
            .run(|i| async move { i.repeater_update(params).await })
            .await??)
    }

    /// `repeater.close`.
    ///
    /// # Errors
    ///
    /// See the method.
    pub async fn repeater_close(&self, id: u64) -> Result<(), HiccupError> {
        Ok(self
            .run(move |i| async move { i.repeater_close(id).await })
            .await??)
    }

    /// `repeater.send`. Cancelling the call cancels the send.
    ///
    /// # Errors
    ///
    /// See the method.
    pub async fn repeater_send(&self, id: u64) -> Result<RepeaterSent, HiccupError> {
        Ok(self
            .run(move |i| async move { i.repeater_send(id).await })
            .await??)
    }

    /// `repeater.history`.
    ///
    /// # Errors
    ///
    /// See the method.
    pub async fn repeater_history(
        &self,
        params: RepeaterHistoryParams,
    ) -> Result<RepeaterHistoryPage, HiccupError> {
        Ok(self
            .run(|i| async move { i.repeater_history(params).await })
            .await??)
    }

    /// `repeater.history_show`.
    ///
    /// # Errors
    ///
    /// See the method.
    pub async fn repeater_history_show(&self, id: u64) -> Result<RepeaterSendItem, HiccupError> {
        Ok(self
            .run(move |i| async move { i.repeater_history_show(id).await })
            .await??)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use hiccup_control::api::{
        MessageKind, NOTIFICATIONS, ProxyStartParams, RepeaterTarget, method, notification,
    };

    use super::*;

    #[test]
    fn every_method_and_notification_is_exported() {
        let source = include_str!("lib.rs");
        for m in hiccup_control::api::METHODS {
            // Events come through `subscribe`.
            if m.name == method::EVENTS_SUBSCRIBE {
                continue;
            }
            let function = format!("pub async fn {}(", m.name.replace('.', "_"));
            assert!(source.contains(&function), "{} is not exported", m.name);
        }
        for n in NOTIFICATIONS {
            // In process, falling behind is a `RecvError`, not a notification.
            if n.name == notification::EVENTS_LAGGED {
                continue;
            }
            assert!(
                Event::from_notification(n.name, (n.params)()).is_some(),
                "{} has no Event",
                n.name
            );
        }
        assert!(Event::from_notification("future.event", serde_json::json!({})).is_none());
    }

    #[derive(Default)]
    struct Collect(Mutex<Vec<String>>);

    impl EventListener for Collect {
        fn on_event(&self, event: Event) {
            self.0.lock().unwrap().push(format!("{event:?}"));
        }
    }

    /// The CLI drives an app: it finds the instance in the registry, and the
    /// app's listener sees what the CLI did.
    #[tokio::test]
    async fn a_served_instance_is_driven_from_outside() {
        let dir = tempfile::tempdir().unwrap();
        let run = dir.path().join("run");
        let hiccup = Hiccup::new(
            "app".into(),
            dir.path().join("data").display().to_string(),
            None,
        )
        .unwrap();
        let events = Arc::new(Collect::default());
        let _subscription = hiccup.subscribe(events.clone());
        hiccup.serve(Some(run.display().to_string())).await.unwrap();

        let record = Registry::new(&run).select(Some("app")).await.unwrap();
        let mut client = hiccup_control::Client::connect(&record).await.unwrap();
        let _: serde_json::Value = client
            .call_value(
                method::PROXY_START,
                serde_json::json!({"listen": ["127.0.0.1:0"]}),
            )
            .await
            .unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !events
            .0
            .lock()
            .unwrap()
            .iter()
            .any(|e| e.starts_with("ProxyState"))
        {
            assert!(std::time::Instant::now() < deadline, "no proxy.state");
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }

        // `hiccup instance stop`: the app learns it, then closes.
        let _: serde_json::Value = client
            .call_value(method::INSTANCE_SHUTDOWN, serde_json::json!({}))
            .await
            .unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(5), hiccup.stopped())
            .await
            .expect("stopped")
            .unwrap();
        hiccup.close().await.unwrap();
        assert!(default_data_dir().is_some());
    }

    /// An exchange through the proxy, exported as `hiccup history export`
    /// writes it, and copied as curl.
    #[tokio::test]
    async fn history_is_exported_and_copied_as_curl() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name).display().to_string();
        let hiccup = Hiccup::new("t".into(), path("data"), Some(path("p.hiccup"))).unwrap();
        let origin = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin_port = origin.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut conn, _) = origin.accept().await.unwrap();
            let mut buf = [0; 1024];
            let _ = conn.read(&mut buf).await.unwrap();
            conn.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok")
                .await
                .unwrap();
        });
        let proxy = hiccup
            .proxy_start(ProxyStartParams {
                listen: vec!["127.0.0.1:0".into()],
                ..ProxyStartParams::default()
            })
            .await
            .unwrap()
            .proxy;
        let mut client = tokio::net::TcpStream::connect(&proxy.listen[0])
            .await
            .unwrap();
        let request = format!("GET http://127.0.0.1:{origin_port}/x HTTP/1.1\r\nHost: h\r\n\r\n");
        client.write_all(request.as_bytes()).await.unwrap();
        let mut response = [0; 64];
        let _ = client.read(&mut response).await.unwrap();

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let id = loop {
            let page = hiccup
                .history_list(HistoryListParams::default())
                .await
                .unwrap();
            if let Some(s) = page.items.first() {
                break s.id;
            }
            assert!(std::time::Instant::now() < deadline, "not recorded");
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        };
        let item = hiccup.history_show(id).await.unwrap();
        let exported = path("export.jsonl");
        let count = hiccup
            .history_export(HistoryListParams::default(), exported.clone())
            .await
            .unwrap();
        assert_eq!(count, 1);
        let text = std::fs::read_to_string(&exported).unwrap();
        let line: HistoryItem = serde_json::from_str(text.trim_end()).unwrap();
        assert_eq!(line, item);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&exported).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }

        let curl = curl_command(item.forwarded, item.summary.tls, item.summary.upstream).unwrap();
        assert_eq!(
            curl,
            format!("curl -H 'Host: h' http://127.0.0.1:{origin_port}/x")
        );
        assert!(curl_command(b"GET".to_vec(), false, "h:80".into()).is_err());
        hiccup.close().await.unwrap();
    }

    /// Editing the text of a message, then reading it back, keeps every
    /// byte that was not edited: the editor's contract (#29).
    #[test]
    fn edited_text_keeps_the_exact_bytes() {
        let raw = b"POST /a HTTP/1.1\r\nHost: h\r\nX: \xff\r\n\r\nline\nnext\\".to_vec();
        let shown = message_text(raw.clone(), MessageKind::Request);
        assert_eq!(shown.body_newline, Newline::Lf);
        let back = |text: String| message_bytes(text, shown.body_newline);
        assert_eq!(back(shown.text.clone()), raw);
        assert!(shown.spans.iter().any(|s| s.kind == SpanKind::Escape));
        assert_eq!(shown.headers[1].value, "\\xff");
        // A header typed with the platform's newline, in the middle.
        let edited = shown.text.replacen("Host: h\n", "Host: h\rY: typed\n", 1);
        let mut expected = raw.clone();
        expected.splice(27..27, b"Y: typed\r\n".iter().copied());
        assert_eq!(back(edited.clone()), expected);
        // A newline typed in the LF body is an LF.
        let typed = edited.replacen("line\n", "line\r\nnew\n", 1);
        let at = expected.len() - b"next\\".len();
        expected.splice(at..at, b"new\n".iter().copied());
        assert_eq!(back(typed), expected);
        assert!(hex_dump(raw).starts_with("00000000  50 4f 53 54"));
        let fixed = update_content_length(
            b"PUT / HTTP/1.1\r\nContent-Length: 1\r\n\r\nabc".to_vec(),
            MessageKind::Request,
        );
        assert_eq!(fixed, b"PUT / HTTP/1.1\r\nContent-Length: 3\r\n\r\nabc");
    }

    /// Every function, as Swift and C# call them; errors come back typed.
    #[tokio::test]
    async fn every_function_reaches_the_core() {
        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name).display().to_string();
        let hiccup = Hiccup::new("t".into(), path("data"), Some(path("p.hiccup"))).unwrap();
        let events = Arc::new(Collect::default());
        let subscription = hiccup.subscribe(events.clone());

        assert_eq!(hiccup.instance_info().await.unwrap().name, "t");
        let started = hiccup
            .proxy_start(ProxyStartParams {
                listen: vec!["127.0.0.1:0".into()],
                ..ProxyStartParams::default()
            })
            .await
            .unwrap();
        let port: u16 = started.proxy.listen[0]
            .rsplit(':')
            .next()
            .unwrap()
            .parse()
            .unwrap();
        assert!(hiccup.proxy_status().await.unwrap().running);

        let status = hiccup
            .intercept_set(InterceptSettingsParams::default())
            .await
            .unwrap();
        assert_eq!(status.pending, 0);
        assert_eq!(hiccup.intercept_status().await.unwrap().pending, 0);
        assert!(hiccup.intercept_list().await.unwrap().is_empty());
        assert_eq!(hiccup.intercept_forward_all().await.unwrap().forwarded, 0);
        let missing = |r: Result<_, HiccupError>| match r {
            Err(HiccupError::Failed { code, .. }) => code,
            Ok(()) => 0,
        };
        assert_ne!(missing(hiccup.intercept_show(9).await.map(drop)), 0);
        assert_ne!(
            missing(
                hiccup
                    .intercept_forward(ForwardParams { id: 9, raw: None })
                    .await
            ),
            0
        );
        assert_ne!(missing(hiccup.intercept_drop(9).await), 0);

        let rules = hiccup
            .scope_add(ScopeRuleParams {
                host: Some("example.com".into()),
                ..ScopeRuleParams::default()
            })
            .await
            .unwrap();
        assert_eq!(rules.rules.len(), 1);
        assert_eq!(hiccup.scope_list().await.unwrap().rules.len(), 1);
        let url = "http://example.com/".to_owned();
        assert!(hiccup.scope_test(url).await.unwrap().in_scope);
        assert!(hiccup.scope_remove(0).await.unwrap().rules.is_empty());
        assert_ne!(missing(hiccup.scope_remove(5).await.map(drop)), 0);

        let page = hiccup
            .history_list(HistoryListParams::default())
            .await
            .unwrap();
        assert!(page.items.is_empty());
        assert_ne!(missing(hiccup.history_show(1).await.map(drop)), 0);
        let view = hiccup
            .message_parse(MessageParseParams {
                raw: b"GET / HTTP/1.1\r\n\r\n".to_vec(),
                kind: MessageKind::Request,
            })
            .await
            .unwrap();
        assert!(view.head_complete);

        // The repeater, sent to the proxy itself: Hiccup's 400 comes back.
        let request = b"GET /x HTTP/1.1\r\n\r\n".to_vec();
        let tab = hiccup
            .repeater_new(RepeaterNewParams {
                target: Some(RepeaterTarget {
                    host: "127.0.0.1".into(),
                    port,
                    tls: false,
                }),
                request: Some(request.clone()),
                ..RepeaterNewParams::default()
            })
            .await
            .unwrap();
        assert_eq!(hiccup.repeater_list().await.unwrap().tabs.len(), 1);
        assert_eq!(
            hiccup.repeater_show(tab.id).await.unwrap().request,
            Some(request)
        );
        let renamed = hiccup
            .repeater_update(RepeaterUpdateParams {
                id: tab.id,
                name: Some("renamed".into()),
                target: None,
                request: None,
                options: None,
            })
            .await
            .unwrap();
        assert_eq!(renamed.name, "renamed");
        let sent = hiccup.repeater_send(tab.id).await.unwrap();
        assert_eq!(sent.sends[0].summary.status, Some(400));
        let history = hiccup
            .repeater_history(RepeaterHistoryParams {
                id: tab.id,
                before: None,
                limit: None,
            })
            .await
            .unwrap();
        let shown = hiccup
            .repeater_history_show(history.items[0].id)
            .await
            .unwrap();
        assert_eq!(shown.response, sent.sends[0].response);
        hiccup.repeater_close(tab.id).await.unwrap();

        assert!(!hiccup.proxy_stop().await.unwrap().running);
        let seen = events.0.lock().unwrap().clone();
        assert!(seen.iter().any(|e| e.starts_with("ProxyState")), "{seen:?}");
        subscription.cancel();
        hiccup.instance_shutdown().await.unwrap();
        hiccup.close().await.unwrap();
        let shown = format!(
            "{}",
            HiccupError::Failed {
                code: 1,
                message: "m".into()
            }
        );
        assert_eq!(shown, "m");
    }
}
