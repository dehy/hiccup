// SPDX-License-Identifier: AGPL-3.0-or-later

//! `hiccup repeater`: tabs, kept in the project, that send a request edited
//! by hand, again and again; and `hiccup send`, one request without an
//! instance.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Subcommand, ValueEnum};
use hiccup_control::Handler;
use hiccup_control::api::{
    ItemParams, RedirectPolicy, RepeaterHistoryPage, RepeaterHistoryParams, RepeaterNewParams,
    RepeaterOptions, RepeaterSent, RepeaterTab, RepeaterTabs, RepeaterTarget, RepeaterUpdateParams,
    method,
};
use hiccup_core::Instance;
use hiccup_proxy::{AbsoluteTarget, Authority};
use serde_json::Value;

use crate::Globals;
use crate::history::decode;
use crate::instance::{self, call_method, to_value};
use crate::intercept::{
    edit_in_editor, editor, escape, for_stdout, introduces_bare_lf, read_input,
};

#[derive(Debug, Subcommand)]
pub enum RepeaterCommand {
    /// Open a tab: from a recorded exchange (--from-history), or from a
    /// request in --file or on standard input.
    New(NewArgs),
    /// List the tabs.
    List,
    /// Show a tab: its target, helpers and request.
    Show(ShowArgs),
    /// Change a tab's request, or its target.
    ///
    /// The request comes from --file, from standard input when it is not a
    /// terminal, or else from $VISUAL / $EDITOR, opened on the request. With
    /// --target and no --file, only the target changes.
    Edit(EditArgs),
    /// Rename a tab.
    Rename {
        /// The tab ID, from `hiccup repeater list`.
        tab: u64,
        /// Its new name.
        name: String,
    },
    /// Close a tab, and forget what was sent from it.
    Close {
        /// The tab ID, from `hiccup repeater list`.
        tab: u64,
    },
    /// Send a tab's request, and print the response.
    Send(SendArgs),
    /// What was sent from a tab, newest first.
    History(HistoryArgs),
}

/// Parses `http[s]://host[:port]`.
fn parse_target(url: &str) -> Result<RepeaterTarget, String> {
    let (tls, target) = AbsoluteTarget::parse_url(url.as_bytes())
        .map_err(|_| "expected http://host[:port] or https://host[:port]".to_owned())?;
    if target.origin_form != b"/" {
        return Err("the target has no path: the path is in the request".to_owned());
    }
    Ok(RepeaterTarget {
        host: target.authority.host,
        port: target.authority.port,
        tls,
    })
}

fn target_url(t: &RepeaterTarget) -> String {
    let authority = Authority {
        host: t.host.clone(),
        port: t.port,
    };
    let scheme = if t.tls { "https" } else { "http" };
    escape(format!("{scheme}://{authority}").as_bytes())
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum Follow {
    Never,
    Always,
    InScope,
}

/// The helpers; all off by default, so that the bytes sent are the request,
/// exactly.
#[derive(Debug, Args)]
pub struct HelperArgs {
    /// Set `Content-Length` to the length of the body (or add it).
    #[arg(long)]
    update_content_length: bool,
    /// Which redirects to follow: in-scope ones are those `hiccup scope`
    /// covers.
    #[arg(long, value_enum, value_name = "WHICH", default_value_t = Follow::Never)]
    follow_redirects: Follow,
    /// Follow at most this many redirects.
    #[arg(long, value_name = "N", default_value_t = 10)]
    max_redirects: u8,
    /// Keep the connection open between sends to the same target.
    #[arg(long)]
    reuse_connection: bool,
}

impl HelperArgs {
    fn options(&self) -> RepeaterOptions {
        RepeaterOptions {
            update_content_length: self.update_content_length,
            redirects: match self.follow_redirects {
                Follow::Never => RedirectPolicy::Never,
                Follow::Always => RedirectPolicy::Always,
                Follow::InScope => RedirectPolicy::InScope,
            },
            max_redirects: self.max_redirects,
            reuse_connection: self.reuse_connection,
        }
    }
}

#[derive(Debug, Args)]
pub struct NewArgs {
    /// Start from this recorded exchange (see `hiccup history list`): the
    /// request as forwarded, to the same upstream.
    #[arg(long, value_name = "ID")]
    from_history: Option<u64>,
    /// Read the request from this file. Without it nor --from-history, it
    /// is read from standard input.
    #[arg(long, value_name = "FILE")]
    file: Option<PathBuf>,
    /// Where to send, e.g. `https://example.com:8443`. Needed without
    /// --from-history.
    #[arg(long, value_name = "URL", value_parser = parse_target,
          required_unless_present = "from_history")]
    target: Option<RepeaterTarget>,
    /// Its name. Default: the request's method and target.
    #[arg(long)]
    name: Option<String>,
    #[command(flatten)]
    helpers: HelperArgs,
}

#[derive(Debug, Args)]
pub struct ShowArgs {
    /// The tab ID, from `hiccup repeater list`.
    tab: u64,
    /// Write only the request's exact bytes, e.g. to edit them in a file.
    #[arg(long)]
    raw: bool,
}

#[derive(Debug, Args)]
pub struct EditArgs {
    /// The tab ID, from `hiccup repeater list`.
    tab: u64,
    /// Read the new request from this file.
    #[arg(long, value_name = "FILE")]
    file: Option<PathBuf>,
    /// A new target, e.g. `http://127.0.0.1:8080`.
    #[arg(long, value_name = "URL", value_parser = parse_target)]
    target: Option<RepeaterTarget>,
}

#[derive(Debug, Args)]
pub struct SendArgs {
    /// The tab ID, from `hiccup repeater list`.
    tab: u64,
    /// Write the response's exact bytes to this file instead of printing
    /// it (the last one, if redirects were followed).
    #[arg(long, value_name = "FILE")]
    raw_out: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct HistoryArgs {
    /// The tab ID, from `hiccup repeater list`.
    tab: u64,
    /// At most this many (at most 1000).
    #[arg(long, default_value_t = 50)]
    limit: u32,
    /// Only sends older than this ID, for the next page.
    #[arg(long, value_name = "ID")]
    before: Option<u64>,
}

/// `hiccup send`: one request, without an instance or a project.
#[derive(Debug, Args)]
pub struct OneShotArgs {
    /// Where to send, e.g. `https://example.com`.
    #[arg(long, value_name = "URL", value_parser = parse_target)]
    target: RepeaterTarget,
    /// Read the request from this file instead of standard input.
    #[arg(long, value_name = "FILE")]
    file: Option<PathBuf>,
    /// Write the response's exact bytes to this file instead of printing
    /// it (the last one, if redirects were followed).
    #[arg(long, value_name = "FILE")]
    raw_out: Option<PathBuf>,
    #[command(flatten)]
    helpers: HelperArgs,
}

pub fn run(command: RepeaterCommand, globals: &Globals) -> ExitCode {
    match command {
        RepeaterCommand::New(args) => new(&args, globals),
        RepeaterCommand::List => call_method(globals, method::REPEATER_LIST, Value::Null, |v| {
            print_tabs(&serde_json::from_value(v).expect("typed"));
        }),
        RepeaterCommand::Show(args) => show(&args, globals),
        RepeaterCommand::Edit(args) => edit(&args, globals),
        RepeaterCommand::Rename { tab, name } => {
            let params = RepeaterUpdateParams {
                name: Some(name),
                ..update(tab)
            };
            call_method(globals, method::REPEATER_UPDATE, to_value(&params), |_| {
                println!("Renamed.");
            })
        }
        RepeaterCommand::Close { tab } => call_method(
            globals,
            method::REPEATER_CLOSE,
            to_value(&ItemParams { id: tab }),
            |_| println!("Closed tab {tab}."),
        ),
        RepeaterCommand::Send(args) => {
            let params = to_value(&ItemParams { id: args.tab });
            let Some(sent) = instance::request(globals, method::REPEATER_SEND, params) else {
                return ExitCode::FAILURE;
            };
            report(sent, args.raw_out.as_deref(), globals.json)
        }
        RepeaterCommand::History(args) => {
            let params = RepeaterHistoryParams {
                id: args.tab,
                before: args.before,
                limit: Some(args.limit),
            };
            call_method(globals, method::REPEATER_HISTORY, to_value(&params), |v| {
                print_history(&serde_json::from_value(v).expect("typed"), &args);
            })
        }
    }
}

fn update(id: u64) -> RepeaterUpdateParams {
    RepeaterUpdateParams {
        id,
        name: None,
        target: None,
        request: None,
        options: None,
    }
}

/// The request from `file` or standard input, if not empty. Errors are
/// printed.
fn request_from(file: Option<&Path>) -> Option<Vec<u8>> {
    let request = read_input(file, true).ok()??;
    if request.is_empty() {
        eprintln!("hiccup: the request is empty");
        return None;
    }
    Some(request)
}

fn new(args: &NewArgs, globals: &Globals) -> ExitCode {
    // From history, the recorded request unless --file replaces it.
    let request = if args.from_history.is_some() && args.file.is_none() {
        None
    } else {
        let Some(request) = request_from(args.file.as_deref()) else {
            return ExitCode::FAILURE;
        };
        Some(data_encoding::BASE64.encode(&request))
    };
    let params = RepeaterNewParams {
        from_history: args.from_history,
        name: args.name.clone(),
        target: args.target.clone(),
        request,
        options: Some(args.helpers.options()),
    };
    call_method(globals, method::REPEATER_NEW, to_value(&params), |v| {
        let tab: RepeaterTab = serde_json::from_value(v).expect("typed");
        println!(
            "Opened tab {}: {} → {}",
            tab.id,
            escape(tab.name.as_bytes()),
            target_url(&tab.target)
        );
    })
}

fn print_tabs(tabs: &RepeaterTabs) {
    if tabs.tabs.is_empty() {
        println!("No repeater tab.");
        return;
    }
    println!("{:>4}  {:<32}  TARGET", "ID", "NAME");
    for t in &tabs.tabs {
        println!(
            "{:>4}  {:<32}  {}{}",
            t.id,
            escape(t.name.as_bytes()),
            target_url(&t.target),
            describe(&t.options)
        );
    }
}

/// The helpers that are on, e.g. ` (update content length, follow
/// redirects: always, at most 10)`; empty when all are off.
fn describe(o: &RepeaterOptions) -> String {
    let mut on = Vec::new();
    if o.update_content_length {
        on.push("update content length".to_owned());
    }
    match o.redirects {
        RedirectPolicy::Never => {}
        RedirectPolicy::Always => on.push(format!("follow redirects, at most {}", o.max_redirects)),
        RedirectPolicy::InScope => on.push(format!(
            "follow redirects in scope, at most {}",
            o.max_redirects
        )),
    }
    if o.reuse_connection {
        on.push("reuse connection".to_owned());
    }
    if on.is_empty() {
        String::new()
    } else {
        format!(" ({})", on.join(", "))
    }
}

/// The tab, with its request. Errors are printed.
fn fetch(globals: &Globals, tab: u64) -> Option<(RepeaterTab, Vec<u8>)> {
    let params = to_value(&ItemParams { id: tab });
    let value = instance::request(globals, method::REPEATER_SHOW, params)?;
    let tab: RepeaterTab = serde_json::from_value(value).expect("typed");
    let request = decode(tab.request.as_deref().unwrap_or_default());
    Some((tab, request))
}

fn show(args: &ShowArgs, globals: &Globals) -> ExitCode {
    if globals.json {
        let params = to_value(&ItemParams { id: args.tab });
        return call_method(globals, method::REPEATER_SHOW, params, |_| {});
    }
    let Some((tab, request)) = fetch(globals, args.tab) else {
        return ExitCode::FAILURE;
    };
    let mut out = Vec::new();
    if !args.raw {
        out = format!(
            "# {} {} → {}{}\n",
            tab.id,
            escape(tab.name.as_bytes()),
            target_url(&tab.target),
            describe(&tab.options)
        )
        .into_bytes();
    }
    out.extend(for_stdout(request, args.raw));
    write_stdout(&out)
}

fn write_stdout(bytes: &[u8]) -> ExitCode {
    let mut stdout = std::io::stdout().lock();
    match stdout.write_all(bytes).and_then(|()| stdout.flush()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

fn edit(args: &EditArgs, globals: &Globals) -> ExitCode {
    let mut params = RepeaterUpdateParams {
        target: args.target.clone(),
        ..update(args.tab)
    };
    if args.file.is_some() || args.target.is_none() {
        let Ok(given) = read_input(args.file.as_deref(), false) else {
            return ExitCode::FAILURE;
        };
        let edited = if let Some(bytes) = given {
            bytes
        } else {
            let Some((_, original)) = fetch(globals, args.tab) else {
                return ExitCode::FAILURE;
            };
            match edit_in_editor(&original, &editor()) {
                Ok(bytes) if bytes == original => {
                    eprintln!("Unchanged.");
                    return ExitCode::SUCCESS;
                }
                Ok(bytes) => {
                    if introduces_bare_lf(&original, &bytes) {
                        eprintln!(
                            "Note: the edited head has bare LF line endings (the original used \
                             CRLF). They are sent as is."
                        );
                    }
                    bytes
                }
                Err(e) => {
                    eprintln!("hiccup: {e}; the tab is unchanged");
                    return ExitCode::FAILURE;
                }
            }
        };
        if edited.is_empty() {
            eprintln!("hiccup: the request is empty; the tab is unchanged");
            return ExitCode::FAILURE;
        }
        params.request = Some(data_encoding::BASE64.encode(&edited));
    }
    call_method(globals, method::REPEATER_UPDATE, to_value(&params), |_| {
        println!("Saved.");
    })
}

/// Prints the result of `repeater.send`: a line per request sent (one per
/// redirect hop), then the last response, or writes it to `raw_out`. Fails
/// if the last request failed.
fn report(value: Value, raw_out: Option<&Path>, json: bool) -> ExitCode {
    let sent: RepeaterSent = serde_json::from_value(value.clone()).expect("typed");
    let Some(last) = sent.sends.last() else {
        eprintln!("hiccup: the instance sent nothing back");
        return ExitCode::FAILURE;
    };
    let response = decode(&last.response);
    if let Some(path) = raw_out
        && let Err(e) = std::fs::write(path, &response)
    {
        eprintln!("hiccup: cannot write {}: {e}", path.display());
        return ExitCode::FAILURE;
    }
    let code = if last.summary.error.is_some() {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    };
    if json {
        crate::print_json(&value);
        return code;
    }
    let mut out = String::new();
    for s in sent.sends.iter().map(|s| &s.summary) {
        let status = s.status.map_or_else(|| "-".to_owned(), |c| c.to_string());
        let mut line = format!(
            "# {status} {} {} B in {:.1} ms",
            target_url(&s.target),
            s.response_size,
            s.timings.total_us as f64 / 1000.0
        );
        if !s.applied.is_empty() {
            line.push_str(&format!(" ({})", s.applied.join(", ")));
        }
        if let Some(error) = &s.error {
            line.push_str(&format!("\n# failed: {}", escape(error.as_bytes())));
        }
        out.push_str(&line);
        out.push('\n');
    }
    let mut out = out.into_bytes();
    if raw_out.is_none() {
        out.extend(for_stdout(response, false));
    }
    if write_stdout(&out) == ExitCode::FAILURE {
        return ExitCode::FAILURE;
    }
    code
}

fn print_history(page: &RepeaterHistoryPage, args: &HistoryArgs) {
    if page.items.is_empty() {
        println!("Nothing sent.");
        return;
    }
    println!(
        "{:>6}  {:>6}  {:>9}  {:>9}  TARGET",
        "ID", "STATUS", "SIZE", "TIME"
    );
    for s in &page.items {
        let status = match (&s.error, s.status) {
            (Some(_), _) => "error".to_owned(),
            (None, Some(status)) => status.to_string(),
            (None, None) => "-".to_owned(),
        };
        println!(
            "{:>6}  {:>6}  {:>7} B  {:>6.1}ms  {}",
            s.id,
            status,
            s.response_size,
            s.timings.total_us as f64 / 1000.0,
            target_url(&s.target)
        );
    }
    if page.items.len() == args.limit as usize {
        let last = page.items.last().expect("not empty").id;
        eprintln!(
            "Older: hiccup repeater history {} --before {last}",
            args.tab
        );
    }
}

/// `hiccup send`: a throwaway instance and project, one tab, one send.
pub fn one_shot(args: &OneShotArgs, globals: &Globals) -> ExitCode {
    let Some(request) = request_from(args.file.as_deref()) else {
        return ExitCode::FAILURE;
    };
    let Some(runtime) = crate::runtime() else {
        return ExitCode::FAILURE;
    };
    let dir = match tempfile::tempdir() {
        Ok(dir) => dir,
        Err(e) => {
            eprintln!("hiccup: cannot create a temporary directory: {e}");
            return ExitCode::FAILURE;
        }
    };
    let sent = runtime.block_on(async {
        let instance = Instance::new("send", dir.path());
        instance.open_project(&dir.path().join("send.hiccup"))?;
        let params = RepeaterNewParams {
            target: Some(args.target.clone()),
            request: Some(data_encoding::BASE64.encode(&request)),
            options: Some(args.helpers.options()),
            ..RepeaterNewParams::default()
        };
        let sent = async {
            let tab = instance
                .call(method::REPEATER_NEW, to_value(&params))
                .await?;
            let id = ItemParams {
                id: tab["id"].as_u64().expect("a tab has an ID"),
            };
            instance.call(method::REPEATER_SEND, to_value(&id)).await
        }
        .await
        .map_err(|e| e.message);
        instance.shutdown().await;
        sent
    });
    match sent {
        Ok(sent) => report(sent, args.raw_out.as_deref(), globals.json),
        Err(e) => {
            eprintln!("hiccup: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::parse_target;

    #[test]
    fn targets_are_urls_without_a_path() {
        let t = parse_target("https://example.com").unwrap();
        assert_eq!((t.host.as_str(), t.port, t.tls), ("example.com", 443, true));
        let t = parse_target("http://[::1]:8080/").unwrap();
        assert_eq!((t.host.as_str(), t.port, t.tls), ("::1", 8080, false));
        assert!(parse_target("example.com:80").is_err());
        assert!(parse_target("ftp://example.com").is_err());
        assert!(parse_target("http://example.com/path").is_err());
    }
}
