// SPDX-License-Identifier: AGPL-3.0-or-later

//! A running Hiccup instance.

mod repeater;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use hiccup_control::api::{
    ExchangeRequestEvent, ExchangeResponseEvent, ForwardAllResult, ForwardParams, HistoryItem,
    HistoryListParams, HistoryPage, HistoryRecordedEvent, HistorySummary, InstanceInfo,
    InterceptResolvedEvent, InterceptSettingsParams, InterceptStatus, ItemParams,
    MessageParseParams, MessageView, PendingItem, PendingSummary, ProxyStartParams,
    ProxyStartResult, ProxyStatus, ScopeRemoveParams, ScopeRuleParams, ScopeRules, ScopeTestParams,
    ScopeTestResult, method, notification,
};
use hiccup_control::{API_VERSION, BoxFuture, ErrorCode, Handler, Notifier, RpcError};
use hiccup_proxy::{
    AbsoluteTarget, CertificateAuthority, Direction, Exchange, InterceptError, InterceptQueue,
    Outcome, Pending, Proxy, QueueEvent, Scheme, Scope, ScopeTarget, Verdict,
};
use hiccup_store::{Filter, StoreError, Summary};
use serde::Serialize;

use crate::project::Project;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::sync::{Mutex, watch};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use tracing::info;

/// One running Hiccup: the state behind the control API.
pub struct Instance {
    name: String,
    data_dir: PathBuf,
    started_at: u64,
    shutdown: CancellationToken,
    proxy: Mutex<Option<RunningProxy>>,
    proxy_running: watch::Sender<bool>,
    /// Outlives proxy restarts: its settings belong to the instance.
    intercept: Arc<InterceptQueue>,
    /// Events for connections that called `events.subscribe`.
    notifier: Notifier,
    /// Where history is recorded, if anywhere; set once, at startup.
    project: std::sync::OnceLock<Arc<Project>>,
    /// One sender per repeater tab.
    senders: std::sync::Mutex<std::collections::HashMap<i64, Arc<hiccup_proxy::Sender>>>,
}

struct RunningProxy {
    stop: CancellationToken,
    task: JoinHandle<()>,
    listen: Vec<String>,
    verify_upstream: bool,
    exchanges: Arc<AtomicU64>,
}

impl RunningProxy {
    fn status(&self) -> ProxyStatus {
        ProxyStatus {
            running: true,
            listen: self.listen.clone(),
            verify_upstream: self.verify_upstream,
            exchanges: self.exchanges.load(Ordering::Relaxed),
        }
    }
}

impl Instance {
    /// An instance named `name`, keeping its data (the CA) in `data_dir`.
    #[must_use]
    pub fn new(name: impl Into<String>, data_dir: impl Into<PathBuf>) -> Arc<Self> {
        let notifier = Notifier::default();
        let events = notifier.clone();
        let intercept = InterceptQueue::with_listener(Arc::new(move |e: QueueEvent<'_>| match e {
            QueueEvent::Held(item) => {
                events.notify(notification::INTERCEPT_PENDING, value(&summary(item)));
            }
            QueueEvent::Resolved { id, outcome } => {
                let outcome = match outcome {
                    Outcome::Forwarded => "forwarded",
                    Outcome::Edited => "edited",
                    Outcome::Dropped => "dropped",
                    Outcome::Abandoned => "abandoned",
                };
                let event = InterceptResolvedEvent {
                    id,
                    outcome: outcome.to_owned(),
                };
                events.notify(notification::INTERCEPT_RESOLVED, value(&event));
            }
        }));
        Arc::new(Self {
            name: name.into(),
            data_dir: data_dir.into(),
            started_at: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_secs()),
            shutdown: CancellationToken::new(),
            proxy: Mutex::new(None),
            proxy_running: watch::channel(false).0,
            intercept,
            notifier,
            project: std::sync::OnceLock::new(),
            senders: std::sync::Mutex::default(),
        })
    }

    /// Records history in the project file at `path` from now on (it is
    /// created if needed).
    ///
    /// # Errors
    ///
    /// Fails if the project cannot be opened, or one already is.
    pub fn open_project(&self, path: &Path) -> Result<(), String> {
        let notifier = self.notifier.clone();
        let project = Project::open(path, move |id| {
            let event = HistoryRecordedEvent {
                id: u64::try_from(id).unwrap_or(0),
            };
            notifier.notify(notification::HISTORY_RECORDED, value(&event));
        })
        .map_err(|e| e.to_string())?;
        self.project
            .set(Arc::new(project))
            .map_err(|_| "a project is already open".to_owned())
    }

    /// The events this instance sends to connections that called
    /// `events.subscribe`: give it to [`hiccup_control::serve`].
    #[must_use]
    pub fn notifier(&self) -> Notifier {
        self.notifier.clone()
    }

    /// Cancelled when the instance is asked to stop (`instance.shutdown`).
    #[must_use]
    pub fn shutdown_token(&self) -> CancellationToken {
        self.shutdown.clone()
    }

    /// Follows whether the proxy is running.
    #[must_use]
    pub fn proxy_running(&self) -> watch::Receiver<bool> {
        self.proxy_running.subscribe()
    }

    /// `instance.info`: describes the instance.
    pub async fn instance_info(&self) -> InstanceInfo {
        InstanceInfo {
            name: self.name.clone(),
            pid: std::process::id(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
            api_version: API_VERSION.to_owned(),
            started_at: self.started_at,
            project: self.project.get().map(|p| p.path.display().to_string()),
        }
    }

    /// `instance.shutdown`: stops the proxy, then the instance, after
    /// returning (so that a caller over the control API gets its answer).
    pub async fn instance_shutdown(&self) {
        let shutdown = self.shutdown.clone();
        let proxy = self.proxy.lock().await.take();
        tokio::spawn(async move {
            if let Some(proxy) = proxy {
                proxy.stop.cancel();
                let _ = proxy.task.await;
            }
            shutdown.cancel();
        });
    }

    /// `proxy.start`: starts the proxy.
    ///
    /// # Errors
    ///
    /// See the `proxy.start` method in `docs/control-api.md`.
    pub async fn proxy_start(
        &self,
        params: ProxyStartParams,
    ) -> Result<ProxyStartResult, RpcError> {
        let mut slot = self.proxy.lock().await;
        if slot.as_ref().is_some_and(|p| !p.task.is_finished()) {
            return Err(RpcError::new(
                ErrorCode::InvalidState,
                "the proxy is already running",
            ));
        }
        let config = crate::params::proxy_config(&params)?;
        let verify_upstream = config.upstream.verify;
        let failed = |e: String| RpcError::new(ErrorCode::Failed, e);

        let (ca, ca_generated) = CertificateAuthority::load_or_generate(&self.data_dir)
            .map_err(|e| failed(format!("cannot load the CA: {e}")))?;
        let ca_sha256 = ca
            .info()
            .sha256
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect::<Vec<_>>()
            .join(":");
        let exchanges = Arc::new(AtomicU64::new(0));
        let counter = exchanges.clone();
        let (on_request, on_response) = (self.notifier.clone(), self.notifier.clone());
        let project = self.project.get().cloned();
        let proxy = Proxy::bind(config)
            .await
            .map_err(|e| failed(e.to_string()))?
            .with_intercept(self.intercept.clone())
            .with_observer(Arc::new(move |e: &Exchange| {
                counter.fetch_add(1, Ordering::Relaxed);
                if let Some(project) = &project {
                    project.record(e);
                }
                on_response.notify(notification::EXCHANGE_RESPONSE, value(&response_event(e)));
            }))
            .with_request_observer(Arc::new(move |e: &Exchange| {
                on_request.notify(notification::EXCHANGE_REQUEST, value(&request_event(e)));
            }))
            .intercept_tls(Arc::new(ca))
            .map_err(|e| RpcError::invalid_params(e.to_string()))?;
        let listen: Vec<String> = proxy
            .local_addrs()
            .iter()
            .map(ToString::to_string)
            .collect();

        let stop = CancellationToken::new();
        let running = self.proxy_running.clone();
        let task = tokio::spawn(proxy.serve(stop.clone()));
        running.send_replace(true);
        info!(listen = ?listen, "proxy started");

        let proxy = RunningProxy {
            stop,
            task,
            listen,
            verify_upstream,
            exchanges,
        };
        let result = ProxyStartResult {
            proxy: proxy.status(),
            ca_generated,
            ca_sha256,
        };
        *slot = Some(proxy);
        self.notifier
            .notify(notification::PROXY_STATE, value(&result.proxy));
        Ok(result)
    }

    /// Stops the proxy, letting in-flight exchanges finish within the grace
    /// period.
    ///
    /// # Errors
    ///
    /// Fails if the proxy is not running.
    pub async fn proxy_stop(&self) -> Result<ProxyStatus, RpcError> {
        let Some(proxy) = self.proxy.lock().await.take() else {
            return Err(RpcError::new(
                ErrorCode::InvalidState,
                "the proxy is not running",
            ));
        };
        proxy.stop.cancel();
        let _ = proxy.task.await;
        self.proxy_running.send_replace(false);
        self.notifier
            .notify(notification::PROXY_STATE, value(&ProxyStatus::default()));
        Ok(ProxyStatus::default())
    }

    /// `proxy.status`: describes the proxy.
    pub async fn proxy_status(&self) -> ProxyStatus {
        self.proxy
            .lock()
            .await
            .as_ref()
            .map_or_else(ProxyStatus::default, RunningProxy::status)
    }

    /// The intercept queue.
    #[must_use]
    pub fn intercept(&self) -> &Arc<InterceptQueue> {
        &self.intercept
    }

    /// `intercept.status`: the intercept settings.
    pub async fn intercept_status(&self) -> InterceptStatus {
        InterceptStatus {
            settings: crate::params::intercept_params(&self.intercept.settings()),
            pending: self.intercept.list().len() as u64,
        }
    }

    /// `intercept.set`: changes the intercept settings.
    ///
    /// # Errors
    ///
    /// See the `intercept.set` method in `docs/control-api.md`.
    pub async fn intercept_set(
        &self,
        params: InterceptSettingsParams,
    ) -> Result<InterceptStatus, RpcError> {
        self.intercept
            .set(crate::params::intercept_settings(&params)?);
        Ok(self.intercept_status().await)
    }

    /// `intercept.list`: the held items, oldest first.
    pub async fn intercept_list(&self) -> Vec<PendingSummary> {
        self.intercept.list().iter().map(summary).collect()
    }

    /// `intercept.show`: a held item, with its bytes.
    ///
    /// # Errors
    ///
    /// Fails if no item has this ID.
    pub async fn intercept_show(&self, id: u64) -> Result<PendingItem, RpcError> {
        let item = self.intercept.get(id).ok_or_else(|| not_found(id))?;
        Ok(PendingItem {
            summary: summary(&item),
            raw: item.raw.to_vec(),
        })
    }

    /// `intercept.forward`: forwards a held item, edited or not.
    ///
    /// # Errors
    ///
    /// Fails if no item has this ID.
    pub async fn intercept_forward(&self, params: ForwardParams) -> Result<(), RpcError> {
        let verdict = match params.raw {
            None => Verdict::Forward,
            Some(raw) => Verdict::ForwardEdited(raw.into()),
        };
        self.resolve(params.id, verdict)
    }

    /// `intercept.drop`: drops a held item.
    ///
    /// # Errors
    ///
    /// Fails if no item has this ID.
    pub async fn intercept_drop(&self, id: u64) -> Result<(), RpcError> {
        self.resolve(id, Verdict::Drop)
    }

    /// `intercept.forward_all`: forwards every held item unchanged.
    pub async fn intercept_forward_all(&self) -> ForwardAllResult {
        ForwardAllResult {
            forwarded: self.intercept.forward_all() as u64,
        }
    }

    fn scope_rules(scope: &Scope) -> ScopeRules {
        ScopeRules {
            rules: scope
                .rules
                .iter()
                .map(crate::params::scope_params)
                .collect(),
        }
    }

    /// `scope.list`: the scope rules.
    pub async fn scope_list(&self) -> ScopeRules {
        Self::scope_rules(&self.intercept.scope())
    }

    /// `scope.add`: adds a scope rule.
    ///
    /// # Errors
    ///
    /// See the `scope.add` method in `docs/control-api.md`.
    pub async fn scope_add(&self, params: ScopeRuleParams) -> Result<ScopeRules, RpcError> {
        let rule = crate::params::scope_rule(&params)?;
        Ok(self.intercept.update_scope(|scope| {
            scope.rules.push(rule);
            Self::scope_rules(scope)
        }))
    }

    /// `scope.remove`: removes the scope rule at `index`.
    ///
    /// # Errors
    ///
    /// Fails if there is no rule at `index`.
    pub async fn scope_remove(&self, index: u64) -> Result<ScopeRules, RpcError> {
        let index = usize::try_from(index).unwrap_or(usize::MAX);
        self.intercept.update_scope(|scope| {
            if index >= scope.rules.len() {
                return Err(RpcError::invalid_params(format!(
                    "no scope rule {index} (there are {})",
                    scope.rules.len()
                )));
            }
            scope.rules.remove(index);
            Ok(Self::scope_rules(scope))
        })
    }

    /// `scope.test`: whether `url` is in scope.
    ///
    /// # Errors
    ///
    /// Fails if `url` is not an `http://` or `https://` URL.
    pub async fn scope_test(&self, url: &str) -> Result<ScopeTestResult, RpcError> {
        let (https, target) = AbsoluteTarget::parse_url(url.as_bytes()).map_err(|_| {
            RpcError::invalid_params(format!("{url:?} is not an http:// or https:// URL"))
        })?;
        let path = String::from_utf8_lossy(&target.origin_form);
        let in_scope = self.intercept.scope().contains(&ScopeTarget {
            scheme: if https { Scheme::Https } else { Scheme::Http },
            host: &target.authority.host,
            port: target.authority.port,
            path: &path,
        });
        Ok(ScopeTestResult { in_scope })
    }

    fn resolve(&self, id: u64, verdict: Verdict) -> Result<(), RpcError> {
        self.intercept
            .resolve(id, verdict)
            .map_err(|InterceptError::NotFound(id)| not_found(id))
    }

    /// Stops the proxy if it runs, then cancels [`shutdown_token`](Self::shutdown_token).
    pub async fn shutdown(&self) {
        let _ = self.proxy_stop().await;
        // The proxy is stopped: write what it recorded.
        if let Some(project) = self.project.get().cloned() {
            let _ = tokio::task::spawn_blocking(move || project.close()).await;
        }
        self.shutdown.cancel();
    }

    fn project(&self) -> Result<Arc<Project>, RpcError> {
        self.project.get().cloned().ok_or_else(|| {
            RpcError::new(
                ErrorCode::InvalidState,
                "no project is open: start the instance with --project FILE",
            )
        })
    }

    /// `history.list`: recorded exchanges, newest first.
    ///
    /// # Errors
    ///
    /// See the `history.list` method in `docs/control-api.md`.
    pub async fn history_list(&self, params: HistoryListParams) -> Result<HistoryPage, RpcError> {
        let limit = params.limit.unwrap_or(100);
        if limit > 1000 {
            return Err(RpcError::invalid_params("`limit` is above 1000"));
        }
        let store = self.project()?.store.clone();
        let filter = Filter {
            host: params.host,
            method: params.method,
            status: params.status,
            mime: params.mime,
            search: params.search.map(String::into_bytes),
            scope: params.in_scope.then(|| self.intercept.scope()),
            after: params.after.map(|a| i64::try_from(a).unwrap_or(i64::MAX)),
        };
        let before = params.before.map(|b| i64::try_from(b).unwrap_or(i64::MAX));
        let items = blocking(move || {
            store
                .lock()
                .expect("not poisoned")
                .list(&filter, before, limit)
        })
        .await?;
        Ok(HistoryPage {
            items: items.iter().map(history_summary).collect(),
        })
    }

    /// `history.show`: a recorded exchange, with its bytes.
    ///
    /// # Errors
    ///
    /// Fails if no project is open or no exchange has this ID.
    pub async fn history_show(&self, id: u64) -> Result<HistoryItem, RpcError> {
        let store = self.project()?.store.clone();
        let key = i64::try_from(id).unwrap_or(-1);
        let record = blocking(move || store.lock().expect("not poisoned").get(key))
            .await?
            .ok_or_else(|| RpcError::invalid_params(format!("no recorded exchange {id}")))?;
        Ok(HistoryItem {
            summary: history_summary(&record.summary),
            received: record.received.to_vec(),
            forwarded: record.forwarded.to_vec(),
            interim: (!record.interim.is_empty()).then(|| record.interim.to_vec()),
            response: record.response.as_deref().map(<[u8]>::to_vec),
            delivered: record.delivered.as_deref().map(<[u8]>::to_vec),
        })
    }

    /// `message.parse`: where the parts of a message are.
    ///
    /// # Errors
    ///
    /// Fails if the head is larger than Hiccup reads.
    pub async fn message_parse(&self, params: MessageParseParams) -> Result<MessageView, RpcError> {
        crate::message::parse(&params)
    }
}

impl Handler for Instance {
    fn call<'a>(
        &'a self,
        method: &'a str,
        params: Value,
    ) -> BoxFuture<'a, Result<Value, RpcError>> {
        Box::pin(async move {
            let done = || reply(&serde_json::json!({}));
            match method {
                method::INSTANCE_INFO => reply(&self.instance_info().await),
                method::INSTANCE_SHUTDOWN => {
                    self.instance_shutdown().await;
                    done()
                }
                method::PROXY_START => reply(&self.proxy_start(parse(params)?).await?),
                method::PROXY_STOP => reply(&self.proxy_stop().await?),
                method::PROXY_STATUS => reply(&self.proxy_status().await),
                method::INTERCEPT_STATUS => reply(&self.intercept_status().await),
                method::INTERCEPT_SET => reply(&self.intercept_set(parse(params)?).await?),
                method::INTERCEPT_LIST => reply(&self.intercept_list().await),
                method::INTERCEPT_SHOW => reply(&self.intercept_show(id(params)?).await?),
                method::INTERCEPT_FORWARD => {
                    self.intercept_forward(parse(params)?).await?;
                    done()
                }
                method::INTERCEPT_DROP => {
                    self.intercept_drop(id(params)?).await?;
                    done()
                }
                method::INTERCEPT_FORWARD_ALL => reply(&self.intercept_forward_all().await),
                method::HISTORY_LIST => reply(&self.history_list(parse(params)?).await?),
                method::HISTORY_SHOW => reply(&self.history_show(id(params)?).await?),
                method::MESSAGE_PARSE => reply(&self.message_parse(parse(params)?).await?),
                method::REPEATER_LIST => reply(&self.repeater_list().await?),
                method::REPEATER_NEW => reply(&self.repeater_new(parse(params)?).await?),
                method::REPEATER_SHOW => reply(&self.repeater_show(id(params)?).await?),
                method::REPEATER_UPDATE => reply(&self.repeater_update(parse(params)?).await?),
                method::REPEATER_CLOSE => {
                    self.repeater_close(id(params)?).await?;
                    done()
                }
                method::REPEATER_SEND => reply(&self.repeater_send(id(params)?).await?),
                method::REPEATER_HISTORY => reply(&self.repeater_history(parse(params)?).await?),
                method::REPEATER_HISTORY_SHOW => {
                    reply(&self.repeater_history_show(id(params)?).await?)
                }
                method::SCOPE_LIST => reply(&self.scope_list().await),
                method::SCOPE_ADD => reply(&self.scope_add(parse(params)?).await?),
                method::SCOPE_REMOVE => {
                    let ScopeRemoveParams { index } = parse(params)?;
                    reply(&self.scope_remove(index).await?)
                }
                method::SCOPE_TEST => {
                    let ScopeTestParams { url } = parse(params)?;
                    reply(&self.scope_test(&url).await?)
                }
                _ => Err(RpcError::new(
                    ErrorCode::MethodNotFound,
                    format!("unknown method {method:?}"),
                )),
            }
        })
    }
}

fn not_found(id: u64) -> RpcError {
    RpcError::new(
        ErrorCode::InvalidState,
        format!("no held item {id} (it may have been resolved or timed out)"),
    )
}

/// Runs a store query off the async runtime.
async fn blocking<T: Send + 'static>(
    query: impl FnOnce() -> Result<T, StoreError> + Send + 'static,
) -> Result<T, RpcError> {
    tokio::task::spawn_blocking(query)
        .await
        .map_err(|e| RpcError::new(ErrorCode::Failed, e.to_string()))?
        .map_err(|e| RpcError::new(ErrorCode::Failed, e.to_string()))
}

fn history_summary(s: &Summary) -> HistorySummary {
    let ms = |d: std::time::Duration| u64::try_from(d.as_millis()).unwrap_or(u64::MAX);
    HistorySummary {
        id: u64::try_from(s.id).unwrap_or(0),
        started_ms: ms(s.started.duration_since(UNIX_EPOCH).unwrap_or_default()),
        duration_ms: ms(s.duration),
        client: s.client.clone(),
        upstream: s.upstream.clone(),
        tls: s.tls,
        method: s.method.clone(),
        target: s.target.clone(),
        status: s.status,
        mime: s.mime.clone(),
        request_size: s.request_size,
        request_truncated: s.request_truncated,
        response_size: s.response_size,
        response_truncated: s.response_truncated,
        request_edited: s.request_edited,
        response_edited: s.response_edited,
        error: s.error.clone(),
    }
}

fn value<T: Serialize>(event: &T) -> Value {
    serde_json::to_value(event).expect("API types serialize")
}

fn request_event(e: &Exchange) -> ExchangeRequestEvent {
    let head = e.received.head();
    ExchangeRequestEvent {
        id: e.id,
        method: String::from_utf8_lossy(head.method()).into_owned(),
        upstream: e.upstream.clone(),
        tls: e.tls,
        target: String::from_utf8_lossy(head.target()).into_owned(),
    }
}

fn response_event(e: &Exchange) -> ExchangeResponseEvent {
    ExchangeResponseEvent {
        id: e.id,
        status: e.response.as_ref().and_then(|r| r.head().status_code()),
        size: e.response.as_ref().map(|r| r.len() as u64),
        duration_ms: u64::try_from(e.duration.as_millis()).unwrap_or(u64::MAX),
        error: e.error.clone(),
    }
}

fn summary(item: &Pending) -> PendingSummary {
    PendingSummary {
        id: item.id,
        direction: match item.direction {
            Direction::Request => "request",
            Direction::Response => "response",
        }
        .to_owned(),
        upstream: item.upstream.clone(),
        tls: item.tls,
        method: item.method.clone(),
        target: item.target.clone(),
        status: item.status,
        size: item.raw.len() as u64,
        age_ms: u64::try_from(item.since.elapsed().as_millis()).unwrap_or(u64::MAX),
    }
}

/// The `id` of methods that take [`ItemParams`].
fn id(params: Value) -> Result<u64, RpcError> {
    parse::<ItemParams>(params).map(|p| p.id)
}

fn parse<T: DeserializeOwned>(params: Value) -> Result<T, RpcError> {
    serde_json::from_value(params).map_err(|e| RpcError::invalid_params(e.to_string()))
}

fn reply<T: Serialize>(value: &T) -> Result<Value, RpcError> {
    serde_json::to_value(value).map_err(|e| RpcError::new(ErrorCode::InternalError, e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn proxy_lifecycle() {
        let dir = tempfile::tempdir().unwrap();
        let instance = Instance::new("t", dir.path());
        let call = |m: &'static str, p: Value| {
            let instance = instance.clone();
            async move { instance.call(m, p).await }
        };

        assert_eq!(
            call(method::PROXY_STATUS, json!({})).await.unwrap()["running"],
            false
        );
        let started = call(method::PROXY_START, json!({"listen": ["127.0.0.1:0"]}))
            .await
            .unwrap();
        assert_eq!(started["proxy"]["running"], true);
        assert_eq!(started["ca_generated"], true);
        assert!(
            started["proxy"]["listen"][0]
                .as_str()
                .unwrap()
                .starts_with("127.0.0.1:")
        );
        assert!(*instance.proxy_running().borrow());

        let again = call(method::PROXY_START, json!({})).await.unwrap_err();
        assert_eq!(again.code, ErrorCode::InvalidState as i64);

        call(method::PROXY_STOP, json!({})).await.unwrap();
        assert!(!*instance.proxy_running().borrow());
        let stopped = call(method::PROXY_STOP, json!({})).await.unwrap_err();
        assert_eq!(stopped.code, ErrorCode::InvalidState as i64);

        // The CA is generated once.
        let restarted = call(method::PROXY_START, json!({"listen": ["127.0.0.1:0"]}))
            .await
            .unwrap();
        assert_eq!(restarted["ca_generated"], false);
        assert_eq!(restarted["ca_sha256"], started["ca_sha256"]);

        let unknown = call("nope", json!({})).await.unwrap_err();
        assert_eq!(unknown.code, ErrorCode::MethodNotFound as i64);
        let bad = call(method::PROXY_START, json!({"listen": "x"}))
            .await
            .unwrap_err();
        assert_eq!(bad.code, ErrorCode::InvalidParams as i64);

        call(method::INSTANCE_SHUTDOWN, json!({})).await.unwrap();
        tokio::time::timeout(
            std::time::Duration::from_secs(10),
            instance.shutdown_token().cancelled(),
        )
        .await
        .unwrap();
    }
}
