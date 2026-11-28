//! Environment-shaped RPC tests: a fake Tcl client exercises the control
//! panel, model lifecycle, viewers, event queue, and histories over the real
//! socket protocol. No Tcl/wish installation is needed.

use std::io;
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::time::Duration;

use actr_engine::json::Json;
use actr_engine::rpc::server::serve_listener;
use actr_engine::rpc::{parse_reply, read_message, reply_ok, write_message, Method};

struct Client {
    stream: TcpStream,
    next_id: i64,
    callbacks: Vec<(String, Option<String>, Vec<Json>)>,
    /// Replies received while waiting for another id. A client may have more
    /// than one request outstanding (`run` plus Stop), and the server answers
    /// them in request order, so an earlier reply can arrive first.
    pending: Vec<Json>,
    /// Test-only counter for the remote `probe` module's query callback.
    probe_queries: usize,
}

impl Client {
    fn connect(addr: std::net::SocketAddr) -> io::Result<Client> {
        let stream = TcpStream::connect(addr)?;
        stream.set_read_timeout(Some(Duration::from_secs(60)))?;
        Ok(Client {
            stream,
            next_id: 1,
            callbacks: Vec::new(),
            pending: Vec::new(),
            probe_queries: 0,
        })
    }

    fn send(&mut self, method: Method, params: Vec<Json>) -> i64 {
        let id = self.next_id;
        self.next_id += 1;
        let method = match method {
            Method::Add => "add",
            Method::Remove => "remove",
            Method::Evaluate => "evaluate",
            Method::Monitor => "monitor",
            Method::RemoveMonitor => "remove-monitor",
            Method::ListCommands => "list-commands",
            Method::ListConnections => "list-connections",
            Method::Check => "check",
            Method::SetName => "set-name",
            Method::Close => "close",
        };
        let msg = Json::Obj(vec![
            ("method".into(), Json::Str(method.into())),
            ("params".into(), Json::Arr(params)),
            ("id".into(), Json::Int(id)),
        ]);
        write_message(&mut self.stream, &msg).expect("send request");
        id
    }

    fn wait(&mut self, id: i64) -> Result<Vec<Json>, String> {
        if let Some(pos) = self
            .pending
            .iter()
            .position(|msg| reply_id(msg) == Some(id))
        {
            return parse_reply(&self.pending.remove(pos));
        }
        loop {
            let msg = read_message(&mut self.stream)
                .expect("read message")
                .expect("connection stayed open");
            if let Some(method) = msg.get("method").and_then(|m| m.as_str()) {
                if method == "evaluate" {
                    let params = match msg.get("params") {
                        Some(Json::Arr(a)) => a.clone(),
                        _ => Vec::new(),
                    };
                    let name = params
                        .first()
                        .and_then(|p| p.as_str())
                        .unwrap_or("")
                        .to_string();
                    let model = params.get(1).and_then(|p| p.as_str()).map(str::to_string);
                    self.callbacks
                        .push((name, model, params.get(2..).unwrap_or(&[]).to_vec()));
                    let rid = msg.get("id").cloned().unwrap_or(Json::Null);
                    let reply = reply_ok(Some(&rid), Json::Arr(vec![Json::Bool(true)]));
                    write_message(&mut self.stream, &reply).expect("send callback reply");
                    continue;
                }
            }
            match reply_id(&msg) {
                Some(got) if got == id => return parse_reply(&msg),
                Some(_) => self.pending.push(msg),
                None => {}
            }
        }
    }

    fn read(&mut self) -> Json {
        read_message(&mut self.stream)
            .expect("read message")
            .expect("connection stayed open")
    }

    fn reply_callback(&mut self, msg: &Json) {
        let id = msg.get("id").cloned().unwrap_or(Json::Null);
        let reply = reply_ok(Some(&id), Json::Arr(vec![Json::Bool(true)]));
        write_message(&mut self.stream, &reply).expect("send callback reply");
    }

    fn set_name(&mut self, name: &str) {
        let id = self.send(Method::SetName, vec![Json::Str(name.into())]);
        self.wait(id).expect("set-name");
    }

    fn add_command(&mut self, name: &str, local: &str) {
        self.add_command_doc(name, local, "");
    }

    fn add_command_doc(&mut self, name: &str, local: &str, doc: &str) {
        let id = self.send(
            Method::Add,
            vec![
                Json::Str(name.into()),
                Json::Str(local.into()),
                Json::Str(doc.into()),
            ],
        );
        self.wait(id).expect("add command");
    }

    fn check(&mut self, name: &str) -> Vec<Json> {
        let id = self.send(Method::Check, vec![Json::Str(name.into())]);
        self.wait(id).expect("check")
    }

    fn remove(&mut self, name: &str) -> Vec<Json> {
        let id = self.send(Method::Remove, vec![Json::Str(name.into())]);
        self.wait(id).expect("remove")
    }

    /// Wait for `id`, answer the first callback only after issuing a nested
    /// `evaluate`, and return the outer reply plus the nested reply.
    fn wait_with_nested_command(
        &mut self,
        id: i64,
        command: &str,
        args: Vec<Json>,
    ) -> Result<(Vec<Json>, Vec<Json>), String> {
        let mut nested_result = Vec::new();
        loop {
            let msg = self.read();
            if msg.get("method").and_then(|m| m.as_str()) == Some("evaluate") {
                let params = match msg.get("params") {
                    Some(Json::Arr(a)) => a.clone(),
                    _ => Vec::new(),
                };
                let name = params
                    .first()
                    .and_then(|p| p.as_str())
                    .unwrap_or("")
                    .to_string();
                let model = params.get(1).and_then(|p| p.as_str()).map(str::to_string);
                self.callbacks
                    .push((name, model, params.get(2..).unwrap_or(&[]).to_vec()));

                let mut nested_params = vec![Json::Str(command.into()), Json::Null];
                nested_params.extend(args.clone());
                let nested_id = self.send(Method::Evaluate, nested_params);
                loop {
                    let nested = self.read();
                    if reply_id(&nested) == Some(nested_id) {
                        nested_result = parse_reply(&nested)?;
                        break;
                    }
                    if nested.get("method").and_then(|m| m.as_str()) == Some("evaluate") {
                        self.reply_callback(&nested);
                    } else {
                        self.pending.push(nested);
                    }
                }

                let callback_id = msg.get("id").cloned().unwrap_or(Json::Null);
                let reply = reply_ok(Some(&callback_id), Json::Arr(vec![Json::Bool(true)]));
                write_message(&mut self.stream, &reply).expect("send callback reply");
                continue;
            }
            match reply_id(&msg) {
                Some(got) if got == id => return Ok((parse_reply(&msg)?, nested_result)),
                Some(_) => self.pending.push(msg),
                None => {}
            }
        }
    }

    fn reply_with_result(&mut self, msg: &Json, result: Json) {
        let id = msg.get("id").cloned().unwrap_or(Json::Null);
        let reply = reply_ok(Some(&id), result);
        write_message(&mut self.stream, &reply).expect("send callback reply");
    }

    fn nested_eval(&mut self, name: &str, args: Vec<Json>) -> Result<Vec<Json>, String> {
        let mut params = vec![Json::Str(name.into()), Json::Null];
        params.extend(args);
        let id = self.send(Method::Evaluate, params);
        loop {
            let msg = self.read();
            if reply_id(&msg) == Some(id) {
                return parse_reply(&msg);
            }
            if msg.get("method").and_then(|m| m.as_str()) == Some("evaluate") {
                self.reply_callback(&msg);
            } else {
                self.pending.push(msg);
            }
        }
    }

    /// Drive the remote `probe` module: the first query answers free, requests
    /// are answered by scheduling the spec into the buffer and releasing it,
    /// and later queries answer busy.
    fn wait_with_probe_callbacks(&mut self, id: i64) -> Result<Vec<Json>, String> {
        loop {
            let msg = self.read();
            if msg.get("method").and_then(|m| m.as_str()) == Some("evaluate") {
                let params = match msg.get("params") {
                    Some(Json::Arr(a)) => a.clone(),
                    _ => Vec::new(),
                };
                let name = params
                    .first()
                    .and_then(|p| p.as_str())
                    .unwrap_or("")
                    .to_string();
                let model = params.get(1).and_then(|p| p.as_str()).map(str::to_string);
                let args = params.get(2..).unwrap_or(&[]).to_vec();
                self.callbacks.push((name.clone(), model, args.clone()));
                match name.as_str() {
                    "query-probe" => {
                        self.probe_queries += 1;
                        let free = self.probe_queries == 1;
                        self.reply_with_result(&msg, Json::Arr(vec![Json::Bool(free)]));
                    }
                    "request-probe" => {
                        let buffer = args
                            .get(1)
                            .cloned()
                            .unwrap_or_else(|| Json::Str("PROBE".into()));
                        let spec = args.get(2).cloned().unwrap_or(Json::Null);
                        let def =
                            self.nested_eval("chunk-spec-to-chunk-def", vec![spec.clone()])?;
                        assert!(
                            matches!(def.first(), Some(Json::Arr(_))),
                            "request spec has no definition: {def:?}"
                        );
                        let options = Json::Arr(vec![
                            Json::Arr(vec![Json::Str("module".into()), Json::Str("probe".into())]),
                            Json::Arr(vec![Json::Str("priority".into()), Json::Int(-1000)]),
                            Json::Arr(vec![Json::Str("requested".into()), Json::Bool(true)]),
                        ]);
                        self.nested_eval(
                            "schedule-set-buffer-chunk",
                            vec![buffer, spec.clone(), Json::Float(0.0), options],
                        )?;
                        self.nested_eval("release-chunk-spec-id", vec![spec])?;
                        self.reply_with_result(&msg, Json::Arr(vec![Json::Bool(true)]));
                    }
                    _ => self.reply_callback(&msg),
                }
                continue;
            }
            match reply_id(&msg) {
                Some(got) if got == id => return parse_reply(&msg),
                Some(_) => self.pending.push(msg),
                None => {}
            }
        }
    }

    /// Wait for `id`, but before answering the first callback issue a nested
    /// `evaluate`. Returns the outer reply and the nested request's error.
    fn wait_with_nested_evaluate(&mut self, id: i64) -> Result<(Vec<Json>, String), String> {
        let mut nested_error = String::new();
        loop {
            let msg = self.read();
            if msg.get("method").and_then(|m| m.as_str()) == Some("evaluate") {
                let params = match msg.get("params") {
                    Some(Json::Arr(a)) => a.clone(),
                    _ => Vec::new(),
                };
                let name = params
                    .first()
                    .and_then(|p| p.as_str())
                    .unwrap_or("")
                    .to_string();
                let model = params.get(1).and_then(|p| p.as_str()).map(str::to_string);
                self.callbacks
                    .push((name, model, params.get(2..).unwrap_or(&[]).to_vec()));
                let nested_id = self.send(
                    Method::Evaluate,
                    vec![Json::Str("mp-time".into()), Json::Null],
                );
                loop {
                    let nested = self.read();
                    if reply_id(&nested) == Some(nested_id) {
                        nested_error = match parse_reply(&nested) {
                            Ok(_) => "nested command unexpectedly succeeded".into(),
                            Err(error) => error,
                        };
                        break;
                    }
                }
                let callback_id = msg.get("id").cloned().unwrap_or(Json::Null);
                let reply = reply_ok(Some(&callback_id), Json::Arr(vec![Json::Bool(true)]));
                write_message(&mut self.stream, &reply).expect("send callback reply");
                continue;
            }
            match reply_id(&msg) {
                Some(got) if got == id => return Ok((parse_reply(&msg)?, nested_error)),
                Some(_) => self.pending.push(msg),
                None => {}
            }
        }
    }

    fn monitor(&mut self, target: &str, monitor: &str) {
        let id = self.send(
            Method::Monitor,
            vec![
                Json::Str(target.into()),
                Json::Str(monitor.into()),
                Json::Str("simple".into()),
            ],
        );
        self.wait(id).expect("monitor");
    }

    fn eval(
        &mut self,
        name: &str,
        model: Option<&str>,
        args: Vec<Json>,
    ) -> Result<Vec<Json>, String> {
        let mut params = vec![
            Json::Str(name.into()),
            model.map(|m| Json::Str(m.into())).unwrap_or(Json::Null),
        ];
        params.extend(args);
        let id = self.send(Method::Evaluate, params);
        self.wait(id)
    }

    fn eval_ok(&mut self, name: &str, model: Option<&str>, args: Vec<Json>) -> Vec<Json> {
        self.eval(name, model, args)
            .unwrap_or_else(|e| panic!("{name}: {e}"))
    }

    fn connections(&mut self) -> Vec<Json> {
        let id = self.send(Method::ListConnections, Vec::new());
        self.wait(id).expect("list-connections")
    }

    fn list_commands(&mut self) -> Vec<Json> {
        let id = self.send(Method::ListCommands, Vec::new());
        self.wait(id).expect("list-commands")
    }
}

fn reply_id(msg: &Json) -> Option<i64> {
    match msg.get("id") {
        Some(Json::Int(n)) => Some(*n),
        _ => None,
    }
}

/// A budget for the interrupt tests: long enough that the whole run cannot
/// finish before the Stop request reaches the actor. Stop is sent as a second
/// request and only gets to the dispatcher after the per-connection reader
/// thread has read it (milliseconds), while `(run 60)` on the looping
/// `run-control` fixture finishes in a handful of milliseconds. Six thousand
/// model seconds is roughly 600k events, well past that delivery latency while
/// still bounded if a real interrupt regression makes the run go the distance.
const INTERRUPTIBLE_RUN_SECS: f64 = 6000.0;

fn model(name: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("models")
        .join(name)
        .to_string_lossy()
        .into_owned()
}

fn json(source: &str) -> Json {
    actr_engine::json::parse(source).unwrap()
}

fn server() -> std::net::SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind test server");
    let addr = listener.local_addr().expect("listener address");
    std::thread::spawn(move || {
        let _ = serve_listener(listener, (100, 0));
    });
    addr
}

fn strings(v: &[Json]) -> Vec<String> {
    match v.first() {
        Some(Json::Arr(a)) => a
            .iter()
            .filter_map(|x| x.as_str().map(str::to_string))
            .collect(),
        _ => Vec::new(),
    }
}

#[test]
fn control_panel_signals_event_queue_and_clear_all() {
    let addr = server();
    let mut c = Client::connect(addr).expect("connect");
    c.add_command("on-start", "on-start");
    c.add_command("on-stop", "on-stop");
    c.add_command("on-reset", "on-reset");
    c.add_command("on-clear", "on-clear");
    c.monitor("run-start", "on-start");
    c.monitor("run-stop", "on-stop");
    c.monitor("reset-step1", "on-reset");
    c.monitor("clear-all-start", "on-clear");

    let loaded = c.eval_ok(
        "load-act-r-model",
        None,
        vec![Json::Str(model("tutorial/unit1/count.lisp"))],
    );
    assert_eq!(loaded.first(), Some(&Json::Bool(true)));

    c.add_command("on-warning", "on-warning");
    c.monitor("warning-trace", "on-warning");
    c.eval_ok("print-warning", None, vec![Json::Str("rpc warning".into())]);
    assert!(
        c.callbacks.iter().any(|(n, _, _)| n == "on-warning"),
        "warning-trace monitor did not run: {:?}",
        c.callbacks
    );

    c.add_command("on-command", "on-command");
    c.add_command("on-general", "on-general");
    c.monitor("command-trace", "on-command");
    c.monitor("general-trace", "on-general");
    c.eval_ok("command-output", None, vec![Json::Str("cmd line".into())]);
    c.eval_ok("act-r-output", None, vec![Json::Str("general line".into())]);
    assert!(c.callbacks.iter().any(|(n, _, args)| n == "on-command"
        && args.first().and_then(|a| a.as_str()) == Some("cmd line\n")));
    assert!(c.callbacks.iter().any(|(n, _, args)| n == "on-general"
        && args.first().and_then(|a| a.as_str()) == Some("general line\n")));

    let queue = c.eval_ok("mp-queue-text", None, Vec::new());
    assert!(
        queue
            .first()
            .and_then(|x| x.as_str())
            .is_some_and(|s| s.contains("Events in the queue")),
        "{queue:?}"
    );

    c.eval_ok("run", None, vec![Json::Float(2.0)]);
    assert!(
        c.callbacks.iter().any(|(n, _, _)| n == "on-start"),
        "missing run-start: {:?}",
        c.callbacks
    );
    assert!(
        c.callbacks.iter().any(|(n, _, _)| n == "on-stop"),
        "missing run-stop: {:?}",
        c.callbacks
    );

    c.eval_ok("reset", None, Vec::new());
    assert!(
        c.callbacks.iter().any(|(n, _, _)| n == "on-reset"),
        "missing reset-step1: {:?}",
        c.callbacks
    );

    c.eval_ok("clear-all", None, Vec::new());
    assert!(
        c.callbacks.iter().any(|(n, _, _)| n == "on-clear"),
        "missing clear-all-start: {:?}",
        c.callbacks
    );
    assert_eq!(
        strings(&c.eval_ok("mp-models", None, Vec::new())),
        Vec::<String>::new()
    );
}

#[test]
fn environment_nil_model_sentinel_runs_against_the_current_model() {
    let addr = server();
    let mut c = Client::connect(addr).expect("connect");
    // The Tcl Environment sends the literal string "nil" whenever no model is
    // selected (`new-server.tcl`); it is not a model name.
    let version = c.eval("act-r-version", Some("nil"), Vec::new());
    assert!(
        version.is_ok(),
        "act-r-version with the nil model sentinel failed: {version:?}"
    );
    let loaded = c.eval_ok(
        "load-act-r-code",
        Some("nil"),
        vec![Json::Str(model("tutorial/unit1/addition.lisp"))],
    );
    assert_eq!(loaded.first(), Some(&Json::Bool(true)));
    assert_eq!(
        strings(&c.eval_ok("mp-models", Some("nil"), Vec::new())),
        vec!["ADDITION".to_string()]
    );
}

#[test]
fn monitor_callbacks_use_the_client_proc_name() {
    let addr = server();
    let mut c = Client::connect(addr).expect("connect");
    // Tcl registers a unique command name but expects the underlying proc.
    c.add_command("create-monitor-1", "create-current-model");
    c.monitor("creating-model", "create-monitor-1");
    c.eval_ok(
        "load-act-r-model",
        None,
        vec![Json::Str(model("tutorial/unit1/count.lisp"))],
    );
    assert!(
        c.callbacks
            .iter()
            .any(|(name, _, _)| name == "create-current-model"),
        "callback did not use the client proc name: {:?}",
        c.callbacks
    );
    assert!(
        !c.callbacks
            .iter()
            .any(|(name, _, _)| name == "create-monitor-1"),
        "callback used the registered command name: {:?}",
        c.callbacks
    );
}

#[test]
fn no_history_data_is_an_empty_result_for_the_tcl_client() {
    let addr = server();
    let mut c = Client::connect(addr).expect("connect");
    // The Tcl Environment's history viewers test `$any == "nil" || $any == ""`;
    // a JSON `false` would be treated as data and start a fetch.
    let available = c.eval_ok(
        "history-data-available",
        None,
        vec![Json::Str("trace-history".into())],
    );
    assert!(
        available.is_empty(),
        "no-data must be an empty result, got {available:?}"
    );
}

#[test]
fn reload_reads_the_file_from_disk_and_loads_another_model() {
    let addr = server();
    let mut c = Client::connect(addr).expect("connect");
    add_window_handler(&mut c);
    let path = std::env::temp_dir().join(format!(
        "actr-reload-{}-{}.lisp",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let source = std::fs::read_to_string(model("tutorial/unit1/count.lisp")).unwrap();
    std::fs::write(
        &path,
        source.replace("(define-model count", "(define-model count2"),
    )
    .unwrap();
    let file = path.to_string_lossy().into_owned();

    c.eval_ok("load-act-r-model", None, vec![Json::Str(file.clone())]);
    assert_eq!(
        strings(&c.eval_ok("mp-models", None, Vec::new())),
        vec!["COUNT2"]
    );
    c.eval_ok(
        "open-exp-window",
        None,
        vec![Json::Str("COUNT2-WIN".into()), Json::Null],
    );

    let edited = std::fs::read_to_string(&path)
        .unwrap()
        .replace("(define-model count2", "(define-model count3");
    std::fs::write(&path, edited).unwrap();
    c.eval_ok("reload", None, Vec::new());
    assert_eq!(
        strings(&c.eval_ok("mp-models", None, Vec::new())),
        vec!["COUNT3"]
    );
    let closes = window_ops(&c, "close");
    assert!(closes.iter().any(|(model, args)| {
        model.as_deref() == Some("COUNT2")
            && args.get(1).and_then(|x| x.as_str()) == Some("COUNT2-WIN")
    }));

    c.eval_ok(
        "load-act-r-model",
        None,
        vec![Json::Str(model("tutorial/unit1/addition.lisp"))],
    );
    // `addition.lisp` has a top-level `(clear-all)`, so it replaces COUNT3.
    assert_eq!(
        strings(&c.eval_ok("mp-models", None, Vec::new())),
        vec!["ADDITION"]
    );
    assert_eq!(
        c.eval_ok("current-model", None, Vec::new()),
        vec![Json::Str("ADDITION".into())]
    );
    let _ = std::fs::remove_file(path);
}

#[test]
fn load_appends_a_model_file_without_clear_all() {
    let addr = server();
    let mut c = Client::connect(addr).expect("connect");
    c.eval_ok(
        "load-act-r-model",
        None,
        vec![Json::Str(model("tutorial/unit1/count.lisp"))],
    );

    let path = std::env::temp_dir().join(format!(
        "actr-append-{}-{}.lisp",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::write(
        &path,
        "(define-model append-test\n  (sgp :v t)\n  (chunk-type goal state)\n  (add-dm (start isa goal state 0))\n  (goal-focus start))\n",
    )
    .unwrap();
    c.eval_ok(
        "load-act-r-model",
        None,
        vec![Json::Str(path.to_string_lossy().into_owned())],
    );
    assert_eq!(
        strings(&c.eval_ok("mp-models", None, Vec::new())),
        vec!["COUNT", "APPEND-TEST"]
    );
    assert_eq!(
        c.eval_ok("current-model", None, Vec::new()),
        vec![Json::Str("APPEND-TEST".into())]
    );
    let _ = std::fs::remove_file(path);
}

#[test]
fn clear_all_file_load_replaces_models_and_does_not_replay_trace() {
    let addr = server();
    let mut c = Client::connect(addr).expect("connect");
    c.add_command("on-trace", "on-trace");
    c.monitor("model-trace", "on-trace");

    c.eval_ok(
        "load-act-r-model",
        None,
        vec![Json::Str(model("tutorial/unit1/addition.lisp"))],
    );
    c.eval_ok("run", None, vec![Json::Float(2.0)]);
    assert!(
        c.callbacks.iter().any(|(name, _, args)| {
            name == "on-trace"
                && args
                    .first()
                    .and_then(|a| a.as_str())
                    .is_some_and(|line| line.contains("Stopped because"))
        }),
        "run did not reach the trace monitor: {:?}",
        c.callbacks
    );

    c.callbacks.clear();
    c.eval_ok(
        "load-act-r-model",
        None,
        vec![Json::Str(model("tutorial/unit1/count.lisp"))],
    );
    assert_eq!(
        strings(&c.eval_ok("mp-models", None, Vec::new())),
        vec!["COUNT"]
    );
    let lines: Vec<&str> = c
        .callbacks
        .iter()
        .filter(|(name, _, _)| name == "on-trace")
        .filter_map(|(_, _, args)| args.first().and_then(|a| a.as_str()))
        .collect();
    assert!(
        lines.iter().all(|line| !line.contains("Stopped because")),
        "loading count.lisp replayed the addition run trace: {lines:?}"
    );
}

#[test]
fn stop_request_interrupts_a_running_request() {
    let addr = server();
    let mut c = Client::connect(addr).expect("connect");
    c.eval_ok(
        "load-act-r-model",
        None,
        vec![Json::Str(model("test-models/run-control.lisp"))],
    );

    // Send the run, then Stop on the same connection. The server must pump
    // the Stop request between run slices instead of blocking on `run`.
    let run_id = c.send(
        Method::Evaluate,
        vec![
            Json::Str("run".into()),
            Json::Null,
            Json::Float(INTERRUPTIBLE_RUN_SECS),
        ],
    );
    let stop_id = c.send(
        Method::Evaluate,
        vec![
            Json::Str("schedule-break-relative".into()),
            Json::Null,
            Json::Int(0),
        ],
    );
    c.wait(stop_id).expect("schedule-break-relative");
    let run = c.wait(run_id).expect("run");
    let time = run
        .first()
        .and_then(|x| x.as_f64())
        .unwrap_or(INTERRUPTIBLE_RUN_SECS);
    assert!(
        time < INTERRUPTIBLE_RUN_SECS,
        "run should stop early after schedule-break-relative, got {time}"
    );
}

#[test]
fn connections_share_one_model_session() {
    let addr = server();
    let mut python = Client::connect(addr).expect("connect python");
    let mut env = Client::connect(addr).expect("connect environment");
    python.set_name("Python task");
    env.set_name("ACT-R Environment");

    python.eval_ok(
        "load-act-r-model",
        None,
        vec![Json::Str(model("tutorial/unit1/count.lisp"))],
    );
    assert_eq!(
        strings(&env.eval_ok("mp-models", None, Vec::new())),
        vec!["COUNT".to_string()]
    );
    assert!(strings(&env.eval_ok("all-productions", None, Vec::new()))
        .iter()
        .any(|p| p.contains("START")));

    let conns = env.connections();
    let Some(Json::Arr(rows)) = conns.first() else {
        panic!("connections is not an array: {conns:?}");
    };
    let names: Vec<&str> = rows
        .iter()
        .filter_map(|row| match row {
            Json::Arr(fields) => fields.first().and_then(Json::as_str),
            _ => None,
        })
        .collect();
    assert!(names.contains(&"Python task"), "{names:?}");
    assert!(names.contains(&"ACT-R Environment"), "{names:?}");
    assert!(names.contains(&"internal ACT-R commands"), "{names:?}");
}

#[test]
fn one_connection_can_stop_another_connection_run() {
    let addr = server();
    let mut runner = Client::connect(addr).expect("connect runner");
    let mut env = Client::connect(addr).expect("connect environment");
    runner.eval_ok(
        "load-act-r-model",
        None,
        vec![Json::Str(model("test-models/run-control.lisp"))],
    );

    let run_id = runner.send(
        Method::Evaluate,
        vec![
            Json::Str("run".into()),
            Json::Null,
            Json::Float(INTERRUPTIBLE_RUN_SECS),
        ],
    );
    let stop_id = env.send(
        Method::Evaluate,
        vec![
            Json::Str("schedule-break-relative".into()),
            Json::Null,
            Json::Int(0),
        ],
    );
    env.wait(stop_id).expect("schedule-break-relative");
    let run = runner.wait(run_id).expect("run");
    let time = run
        .first()
        .and_then(|x| x.as_f64())
        .unwrap_or(INTERRUPTIBLE_RUN_SECS);
    assert!(
        time < INTERRUPTIBLE_RUN_SECS,
        "shared run should stop early after another connection breaks it, got {time}"
    );
}

#[test]
fn trace_monitor_services_requests_on_the_owning_connection() {
    let addr = server();
    let mut python = Client::connect(addr).expect("connect python");
    let mut env = Client::connect(addr).expect("connect environment");
    env.add_command("env-trace", "env-trace");
    env.monitor("model-trace", "env-trace");

    let python = std::thread::spawn(move || {
        python.eval_ok(
            "load-act-r-model",
            None,
            vec![Json::Str(model("tutorial/unit1/count.lisp"))],
        );
        python.eval_ok("run", None, vec![Json::Float(2.0)]);
        python
    });

    for _ in 0..1000 {
        // Keep reading this connection so a trace callback can be answered
        // while the other connection is still inside `run`.
        let id = env.send(
            Method::Evaluate,
            vec![Json::Str("get-time".into()), Json::Null],
        );
        env.wait(id).expect("get-time");
        if python.is_finished() {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let _ = python.join().expect("python task");
    assert!(
        env.callbacks.iter().any(|(name, _, _)| name == "env-trace"),
        "trace monitor was not called: {:?}",
        env.callbacks
    );
}

#[test]
fn disconnecting_removes_owned_commands_and_monitors() {
    let addr = server();
    let mut owner = Client::connect(addr).expect("connect owner");
    let mut env = Client::connect(addr).expect("connect environment");
    owner.set_name("owner");
    env.set_name("ACT-R Environment");
    owner.add_command("gone-command", "gone-command");
    owner.monitor("model-trace", "gone-command");

    drop(owner);
    for _ in 0..100 {
        let rows = env.connections();
        let Some(Json::Arr(rows)) = rows.first() else {
            panic!("connections is not an array: {rows:?}");
        };
        let owner_gone = !rows.iter().any(|row| {
            matches!(row, Json::Arr(fields)
                if fields.first().and_then(Json::as_str) == Some("owner"))
        });
        if owner_gone {
            let listed = env.list_commands();
            let Some(Json::Arr(items)) = listed.first() else {
                panic!("list-commands is not an array: {listed:?}");
            };
            assert!(
                !items.iter().any(|item| {
                    matches!(item, Json::Obj(fields)
                        if fields.iter().any(|(k, v)| k == "name"
                            && v.as_str() == Some("gone-command")))
                }),
                "disconnected owner's command is still registered"
            );
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("owner connection was not removed");
}

#[test]
fn multi_model_run_emits_both_model_columns() {
    let addr = server();
    let mut c = Client::connect(addr).expect("connect");
    c.add_command("on-trace", "on-trace");
    c.monitor("model-trace", "on-trace");
    c.eval_ok(
        "load-act-r-model",
        None,
        vec![Json::Str(model(
            "examples/multiple-models/unit-1-together-1-mp.lisp",
        ))],
    );
    c.eval_ok("run", None, vec![Json::Float(2.0)]);
    let lines: Vec<&str> = c
        .callbacks
        .iter()
        .filter(|(n, _, _)| n == "on-trace")
        .filter_map(|(_, _, args)| args.first().and_then(|a| a.as_str()))
        .collect();
    assert!(lines.iter().any(|l| l.contains("COUNT")), "{lines:?}");
    assert!(lines.iter().any(|l| l.contains("ADDITION")), "{lines:?}");
    let stops: Vec<_> = lines
        .iter()
        .filter(|l| l.contains("Stopped because"))
        .collect();
    assert_eq!(stops.len(), 1, "{lines:?}");
    assert!(stops[0].contains(" - "), "{lines:?}");
    c.eval_ok("clear-all", None, Vec::new());
    assert_eq!(
        strings(&c.eval_ok("mp-models", None, Vec::new())),
        Vec::<String>::new()
    );
}

#[test]
fn builtin_commands_expose_lisp_documentation() {
    let addr = server();
    let mut c = Client::connect(addr).expect("connect");

    let checked = c.check("add-dm");
    assert!(
        matches!(checked.first(), Some(Json::Bool(true))),
        "{checked:?}"
    );
    let doc = checked.get(2).and_then(|v| v.as_str()).unwrap_or("");
    assert!(doc.contains("declarative memory"), "add-dm doc: {doc:?}");

    let checked = c.check("goal-focus");
    let doc = checked.get(2).and_then(|v| v.as_str()).unwrap_or("");
    assert!(doc.contains("goal buffer"), "goal-focus doc: {doc:?}");
}

#[test]
fn overridable_builtin_remove_add_and_restore_round_trip() {
    let addr = server();
    let mut c = Client::connect(addr).expect("connect");

    assert_eq!(c.check("add-dm").first(), Some(&Json::Bool(true)));
    assert_eq!(c.remove("add-dm").first(), Some(&Json::Bool(true)));
    assert_eq!(c.check("add-dm").first(), Some(&Json::Null));

    c.add_command_doc("add-dm", "add-dm", "remote add-dm");
    let owned = c.check("add-dm");
    assert_eq!(owned.first(), Some(&Json::Bool(true)));
    assert_eq!(owned.get(1), Some(&Json::Bool(true)));
    assert_eq!(owned.get(2).and_then(|v| v.as_str()), Some("remote add-dm"));

    assert_eq!(c.remove("add-dm").first(), Some(&Json::Bool(true)));
    let restored = c.check("add-dm");
    assert_eq!(restored.first(), Some(&Json::Bool(true)));
    assert_eq!(restored.get(1), Some(&Json::Bool(false)));
    assert!(
        restored
            .get(2)
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .contains("declarative memory"),
        "restored doc: {restored:?}"
    );
}

#[test]
fn non_overridable_builtin_removal_is_rejected_with_a_message() {
    let addr = server();
    let mut c = Client::connect(addr).expect("connect");

    let result = c.remove("run");
    assert_eq!(result.first(), Some(&Json::Bool(false)));
    assert!(
        result
            .get(1)
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .contains("cannot be removed"),
        "{result:?}"
    );
    assert_eq!(c.check("run").first(), Some(&Json::Bool(true)));
}

#[test]
fn remote_module_definition_round_trips_over_rpc() {
    let addr = server();
    let mut c = Client::connect(addr).expect("connect");
    let define = |name: &str| {
        vec![
            Json::Str(name.into()),
            Json::Null,
            Json::Null,
            json(r#"[["creation","create-round-trip"]]"#),
        ]
    };

    let builtin = c.eval_ok("undefine-module", None, vec![Json::Str("goal".into())]);
    assert_eq!(builtin.first(), Some(&Json::Bool(true)));

    let result = c.eval_ok("define-module", None, define("round-trip"));
    assert_eq!(result.first().and_then(|v| v.as_str()), Some("round-trip"));
    let error = c
        .eval("define-module", None, define("round-trip"))
        .unwrap_err();
    assert!(error.contains("already exists"), "{error}");

    let result = c.eval_ok(
        "undefine-module",
        None,
        vec![Json::Str("round-trip".into())],
    );
    assert_eq!(result.first(), Some(&Json::Bool(true)));
    let result = c.eval_ok("define-module", None, define("round-trip"));
    assert_eq!(result.first().and_then(|v| v.as_str()), Some("round-trip"));
}

#[test]
fn remote_module_sync_callbacks_reach_the_client() {
    let addr = server();
    let mut c = Client::connect(addr).expect("connect");

    let defined = c.eval_ok(
        "define-module",
        None,
        vec![
            Json::Str("probe".into()),
            json(r#"[["probe"]]"#),
            Json::Null,
            json(r#"[["creation","create-probe"],["query","query-probe"]]"#),
        ],
    );
    assert_eq!(defined.first().and_then(|v| v.as_str()), Some("probe"));

    c.eval_ok(
        "load-act-r-model",
        None,
        vec![Json::Str(model("rpc-modules/probe.lisp"))],
    );
    c.eval_ok("run-n-events", None, vec![Json::Int(5)]);

    let created = c
        .callbacks
        .iter()
        .find(|(name, _, _)| name == "create-probe")
        .unwrap_or_else(|| panic!("no create callback: {:?}", c.callbacks));
    assert_eq!(created.1.as_deref(), Some("PROBE-MODEL"));
    assert_eq!(created.2, vec![Json::Str("PROBE-MODEL".into())]);

    let query = c
        .callbacks
        .iter()
        .find(|(name, _, _)| name == "query-probe")
        .unwrap_or_else(|| panic!("no query callback: {:?}", c.callbacks));
    assert_eq!(
        query.2,
        vec![
            Json::Str("PROBE-MODEL".into()),
            Json::Str("PROBE".into()),
            Json::Str("STATE".into()),
            Json::Str("FREE".into())
        ]
    );
}

#[test]
fn synchronous_module_callbacks_reject_nested_commands() {
    let addr = server();
    let mut c = Client::connect(addr).expect("connect");

    c.eval_ok(
        "define-module",
        None,
        vec![
            Json::Str("nested-probe".into()),
            Json::Null,
            Json::Null,
            json(r#"[["creation","create-nested"]]"#),
        ],
    );
    let id = c.send(
        Method::Evaluate,
        vec![
            Json::Str("load-act-r-model".into()),
            Json::Null,
            Json::Str(model("tutorial/unit1/count.lisp")),
        ],
    );
    let (reply, nested_error) = c.wait_with_nested_evaluate(id).expect("load");
    assert_eq!(reply.first(), Some(&Json::Bool(true)), "{reply:?}");
    assert!(
        nested_error.contains("Nested ACT-R commands are not allowed"),
        "nested error: {nested_error:?}"
    );
    assert!(
        c.callbacks
            .iter()
            .any(|(name, _, _)| name == "create-nested"),
        "callbacks: {:?}",
        c.callbacks
    );
}

#[test]
fn remote_module_request_spec_schedules_a_buffer_chunk() {
    let addr = server();
    let mut c = Client::connect(addr).expect("connect");
    c.eval_ok(
        "define-module",
        None,
        vec![
            Json::Str("probe".into()),
            json(r#"[["probe"]]"#),
            Json::Null,
            json(r#"[["query","query-probe"],["request","request-probe"]]"#),
        ],
    );

    let id = c.send(
        Method::Evaluate,
        vec![
            Json::Str("load-act-r-model".into()),
            Json::Null,
            Json::Str(model("rpc-modules/request-probe.lisp")),
        ],
    );
    let reply = c.wait_with_probe_callbacks(id).expect("load");
    assert_eq!(reply.first(), Some(&Json::Bool(true)), "{reply:?}");

    let id = c.send(
        Method::Evaluate,
        vec![Json::Str("run".into()), Json::Null, Json::Float(0.1)],
    );
    let reply = c.wait_with_probe_callbacks(id).expect("run");
    assert!(reply.first().is_some(), "{reply:?}");

    let chunk = c.eval_ok("buffer-read", None, vec![Json::Str("probe".into())]);
    assert!(
        chunk.first().and_then(|value| value.as_str()).is_some(),
        "buffer not set: {chunk:?}"
    );
    let value = c.eval_ok(
        "buffer-slot-value",
        None,
        vec![Json::Str("probe".into()), Json::Str("state".into())],
    );
    assert_eq!(
        value
            .first()
            .and_then(|value| value.as_str())
            .map(str::to_ascii_lowercase)
            .as_deref(),
        Some("ready"),
        "{value:?}"
    );
    assert!(
        c.callbacks
            .iter()
            .any(|(name, _, _)| name == "request-probe"),
        "callbacks: {:?}",
        c.callbacks
    );
}

#[test]
fn load_dispatch_remote_goal_focus_can_issue_nested_commands() {
    let addr = server();
    let mut c = Client::connect(addr).expect("connect");
    assert_eq!(c.remove("goal-focus").first(), Some(&Json::Bool(true)));
    c.add_command("goal-focus", "goal-focus");

    let id = c.send(
        Method::Evaluate,
        vec![
            Json::Str("load-act-r-model".into()),
            Json::Null,
            Json::Str(model("tutorial/unit1/count.lisp")),
        ],
    );
    let (reply, nested) = c
        .wait_with_nested_command(id, "mp-time", Vec::new())
        .expect("load");
    assert_eq!(reply.first(), Some(&Json::Bool(true)), "{reply:?}");
    assert!(nested.first().is_some(), "nested reply: {nested:?}");
    assert!(
        c.callbacks.iter().any(|(name, _, _)| name == "goal-focus"),
        "goal-focus callback missing: {:?}",
        c.callbacks
    );
}

#[test]
fn runtime_goal_focus_spec_list_reaches_the_client_as_a_chunk_name() {
    let addr = server();
    let mut c = Client::connect(addr).expect("connect");
    assert_eq!(c.remove("goal-focus").first(), Some(&Json::Bool(true)));
    c.add_command("goal-focus", "goal-focus");
    c.eval_ok(
        "load-act-r-model",
        None,
        vec![Json::Str(model("tutorial/unit1/count.lisp"))],
    );
    c.callbacks.clear();

    c.eval_ok(
        "goal-focus",
        None,
        vec![json(r#"["ISA","count-from","start","one","end","three"]"#)],
    );
    let callback = c
        .callbacks
        .iter()
        .find(|(name, _, _)| name == "goal-focus")
        .unwrap_or_else(|| panic!("no goal-focus callback: {:?}", c.callbacks));
    let arg = callback.2.last().cloned().unwrap_or(Json::Null);
    assert!(
        arg.as_str().is_some(),
        "goal-focus arg was not a chunk name: {arg:?}"
    );
}

#[test]
fn schedule_after_module_dispatches_a_client_command() {
    let addr = server();
    let mut c = Client::connect(addr).expect("connect");
    c.eval_ok(
        "load-act-r-model",
        None,
        vec![Json::Str(model("tutorial/unit1/count.lisp"))],
    );
    c.add_command("after-marker", "after-marker");
    c.eval_ok(
        "schedule-event-after-module",
        None,
        vec![
            Json::Str("goal".into()),
            Json::Str("after-marker".into()),
            json(r#"[["params",[]]]"#),
        ],
    );
    let spec = c.eval_ok(
        "define-chunk-spec",
        None,
        vec![
            Json::Str("isa".into()),
            Json::Str("goal".into()),
            Json::Str("state".into()),
            Json::Str("free".into()),
        ],
    );
    let spec = spec
        .first()
        .and_then(|value| value.as_f64())
        .expect("spec id");
    c.eval_ok(
        "schedule-set-buffer-chunk",
        None,
        vec![
            Json::Str("goal".into()),
            Json::Int(spec as i64),
            Json::Float(0.0),
            json(r#"[["priority",":max"]]"#),
        ],
    );
    c.eval_ok("run", None, vec![Json::Float(0.1)]);
    assert!(
        c.callbacks
            .iter()
            .any(|(name, _, _)| name == "after-marker"),
        "after-module command missing: {:?}",
        c.callbacks
    );
}

#[test]
fn deferred_module_callback_can_issue_nested_commands() {
    let addr = server();
    let mut c = Client::connect(addr).expect("connect");
    c.add_command("deferred-marker", "deferred-marker");
    c.eval_ok(
        "define-module",
        None,
        vec![
            Json::Str("deferred".into()),
            Json::Null,
            Json::Null,
            json(r#"[["reset","reset-deferred"]]"#),
        ],
    );

    let id = c.send(
        Method::Evaluate,
        vec![
            Json::Str("load-act-r-model".into()),
            Json::Null,
            Json::Str(model("tutorial/unit1/count.lisp")),
        ],
    );
    let (reply, nested) = c
        .wait_with_nested_command(
            id,
            "set-parameter-value",
            vec![Json::Str(":rt".into()), Json::Float(0.25)],
        )
        .expect("load");
    assert_eq!(reply.first(), Some(&Json::Bool(true)), "{reply:?}");
    assert_eq!(nested, vec![Json::Bool(true)], "nested parameter reply");

    let value = c.eval_ok("get-parameter-value", None, vec![Json::Str(":rt".into())]);
    assert_eq!(
        value.first().and_then(|value| value.as_str()),
        Some("0.25"),
        "{value:?}"
    );
    assert!(
        c.callbacks
            .iter()
            .any(|(name, _, _)| name == "reset-deferred"),
        "reset callback missing: {:?}",
        c.callbacks
    );
}

#[test]
fn overridden_builtin_dispatch_reaches_the_client() {
    let addr = server();
    let mut c = Client::connect(addr).expect("connect");

    assert_eq!(c.remove("add-dm").first(), Some(&Json::Bool(true)));
    c.add_command("add-dm", "add-dm");
    c.eval_ok(
        "load-act-r-model",
        None,
        vec![Json::Str(model("tutorial/unit1/count.lisp"))],
    );
    assert!(
        c.callbacks.iter().any(|(name, _, _)| name == "add-dm"),
        "callbacks: {:?}",
        c.callbacks
    );

    c.eval_ok("clear-all", None, Vec::new());
    assert_eq!(c.remove("add-dm").first(), Some(&Json::Bool(true)));
}

#[test]
fn viewers_connections_and_history_round_trip() {
    let addr = server();
    let mut c = Client::connect(addr).expect("connect");
    c.set_name("ACT-R Environment");
    c.add_command_doc("env-probe", "env-probe", "probe documentation");
    let checked = c.check("env-probe");
    assert_eq!(
        checked.get(2).and_then(|v| v.as_str()),
        Some("probe documentation")
    );
    c.eval_ok(
        "load-act-r-model",
        None,
        vec![Json::Str(model("tutorial/unit1/count.lisp"))],
    );
    c.eval_ok("run", None, vec![Json::Float(2.0)]);

    let prods = strings(&c.eval_ok("all-productions", None, Vec::new()));
    assert!(!prods.is_empty());
    let chunks = strings(&c.eval_ok("filter-dm-chunks", None, vec![Json::Str("_none_".into())]));
    assert!(!chunks.is_empty());
    let detail = c.eval_ok("dm-chunk-details", None, vec![Json::Str(chunks[0].clone())]);
    assert!(detail[0]
        .as_str()
        .is_some_and(|s| s.contains("Declarative parameters")));
    let prod = c.eval_ok(
        "production-details",
        None,
        vec![Json::Str(prods[0].clone())],
    );
    assert!(prod[0]
        .as_str()
        .is_some_and(|s| s.contains("Parameters for production")));
    let params = strings(&c.eval_ok("sorted-module-names", None, Vec::new()));
    assert!(params.iter().any(|m| m == "BLENDING"));
    let pdetail = c.eval_ok(
        "printed-parameter-details",
        None,
        vec![Json::Str(":RT".into())],
    );
    assert!(pdetail[0].as_str().is_some_and(|s| s.starts_with(":RT ")));

    let conns = c.connections();
    let Some(Json::Arr(entries)) = conns.first() else {
        panic!("connections is not an array: {conns:?}");
    };
    let Some(Json::Arr(first)) = entries.first() else {
        panic!("no connection entry: {conns:?}");
    };
    assert_eq!(first[0].as_str(), Some("ACT-R Environment"));
    assert!(
        first[2].as_f64().is_some_and(|v| v > 0.0),
        "received counter: {first:?}"
    );
    assert!(
        first[3].as_f64().is_some_and(|v| v > 0.0),
        "sent counter: {first:?}"
    );
    let Some(Json::Arr(cmds)) = first.get(4) else {
        panic!("connection commands missing: {first:?}");
    };
    assert!(cmds.iter().any(|n| n.as_str() == Some("env-probe")));

    c.eval_ok(
        "record-history",
        None,
        vec![Json::Str("trace-history".into())],
    );
    c.eval_ok("run", None, vec![Json::Float(2.0)]);
    let available = c.eval_ok(
        "history-data-available",
        None,
        vec![Json::Str("trace-history".into())],
    );
    assert_eq!(available.first(), Some(&Json::Bool(true)));
    let id = c.eval_ok(
        "start-incremental-history-data",
        None,
        vec![Json::Str("trace-history".into()), Json::Int(16000)],
    );
    let mut chunks = Vec::new();
    loop {
        let got = c.eval_ok("get-incremental-history-data", None, id.clone());
        if got.is_empty() {
            // The Tcl Environment's `while {$start != ""}` loop relies on an
            // empty result list; a `[""]` result arrives there as `{}`.
            break;
        }
        match got.first().and_then(|x| x.as_str()) {
            Some("") => panic!("end-of-stream must be an empty result, not [\"\"]"),
            Some(s) => chunks.push(s.to_string()),
            None => panic!("unexpected incremental chunk: {got:?}"),
        }
    }
    assert!(!chunks.is_empty(), "trace-history produced no chunks");
}
#[test]
fn multi_model_stepper_callbacks_include_the_model() {
    let addr = server();
    let mut c = Client::connect(addr).expect("connect");
    c.add_command("next-event", "next-event");
    c.add_command("update-event", "update-event");
    c.eval_ok(
        "load-act-r-model",
        None,
        vec![Json::Str(model(
            "examples/multiple-models/unit-1-together-1-mp.lisp",
        ))],
    );
    let started = c
        .eval(
            "start-stepper",
            None,
            vec![
                Json::Bool(false),
                Json::Bool(false),
                Json::Str("next-event".into()),
                Json::Str("update-event".into()),
            ],
        )
        .expect("start stepper");
    let stepper_id = started[1].as_str().expect("stepper id").to_string();
    c.eval_ok(
        "set-stepper-ready",
        None,
        vec![Json::Str(stepper_id.clone())],
    );

    let run_id = c.send(
        Method::Evaluate,
        vec![Json::Str("run".into()), Json::Null, Json::Float(2.0)],
    );
    let mut paused_models = Vec::new();
    let mut updates = 0;
    let mut steps = 0;
    loop {
        let msg = c.read();
        if msg.get("method").is_some() {
            let params = match msg.get("params") {
                Some(Json::Arr(a)) => a.clone(),
                _ => Vec::new(),
            };
            let callback = params.first().and_then(|p| p.as_str()).unwrap_or("");
            let model = params.get(1).and_then(|p| p.as_str()).map(str::to_string);
            c.reply_callback(&msg);
            match callback {
                "next-event" => {
                    paused_models.push(model);
                    if steps < 3 {
                        c.eval_ok("step-stepper", None, vec![Json::Str(stepper_id.clone())]);
                        steps += 1;
                    } else {
                        c.eval_ok(
                            "step-stepper",
                            None,
                            vec![Json::Str(stepper_id.clone()), Json::Bool(true)],
                        );
                    }
                }
                "update-event" => updates += 1,
                _ => {}
            }
            continue;
        }
        let rid = msg.get("id").and_then(|i| match i {
            Json::Int(n) => Some(*n),
            _ => None,
        });
        if rid == Some(run_id) {
            parse_reply(&msg).expect("run reply");
            break;
        }
    }
    assert!(!paused_models.is_empty(), "no stepper pauses");
    assert!(
        paused_models
            .iter()
            .flatten()
            .all(|m| m == "COUNT" || m == "SEMANTIC" || m == "ADDITION"),
        "{paused_models:?}"
    );
    assert!(updates > 0, "no stepper updates");
}

fn options(pairs: Vec<(&str, Json)>) -> Json {
    Json::Arr(
        pairs
            .into_iter()
            .map(|(k, v)| Json::Arr(vec![Json::Str(k.into()), v]))
            .collect(),
    )
}

fn window_ops(c: &Client, op: &str) -> Vec<(Option<String>, Vec<Json>)> {
    c.callbacks
        .iter()
        .filter(|(name, _, _)| name == "env-vv")
        .filter_map(|(_, model, args)| {
            let flat = match args.first() {
                Some(Json::Arr(a)) => a.clone(),
                _ => args.clone(),
            };
            (flat.first().and_then(|a| a.as_str()) == Some(op)).then(|| (model.clone(), flat))
        })
        .collect()
}

fn recent_window_ops(c: &Client, start: usize) -> Vec<Vec<Json>> {
    c.callbacks[start..]
        .iter()
        .filter(|(name, _, _)| name == "env-vv")
        .map(|(_, _, args)| match args.first() {
            Some(Json::Arr(a)) => a.clone(),
            _ => args.clone(),
        })
        .collect()
}

fn add_window_handler(c: &mut Client) {
    c.add_command("env-vv", "env-vv");
    c.eval_ok(
        "add-virtual-window-handler",
        None,
        vec![Json::Str("env-vv".into())],
    );
}

#[test]
fn window_ops_are_one_list_for_the_tcl_handler() {
    let addr = server();
    let mut c = Client::connect(addr).expect("connect");
    add_window_handler(&mut c);
    c.eval_ok(
        "load-act-r-model",
        None,
        vec![Json::Str(model("tutorial/unit1/count.lisp"))],
    );
    c.eval_ok(
        "open-exp-window",
        None,
        vec![Json::Str("LIST-WIN".into()), Json::Null],
    );
    let open = c
        .callbacks
        .iter()
        .filter(|(name, _, _)| name == "env-vv")
        .find(|(_, _, args)| {
            matches!(args.first(), Some(Json::Arr(op))
                if op.first().and_then(|x| x.as_str()) == Some("open"))
        })
        .expect("open window callback");
    assert_eq!(open.2.len(), 1, "window op must be one argument: {open:?}");
    let Json::Arr(op) = &open.2[0] else {
        panic!("window op was not a list: {open:?}");
    };
    assert_eq!(op.first().and_then(|x| x.as_str()), Some("open"));
}

#[test]
fn agi_image_commands_create_add_remove_and_readd() {
    let addr = server();
    let mut c = Client::connect(addr).expect("connect");
    add_window_handler(&mut c);
    c.eval_ok(
        "load-act-r-model",
        None,
        vec![Json::Str(model("tutorial/unit1/count.lisp"))],
    );
    c.eval_ok(
        "open-exp-window",
        None,
        vec![Json::Str("IMAGE-WIN".into()), Json::Null],
    );
    c.eval_ok("install-device", None, vec![Json::Str("IMAGE-WIN".into())]);

    let key = c
        .eval_ok(
            "create-image-for-exp-window",
            None,
            vec![
                Json::Str("IMAGE-WIN".into()),
                Json::Str("logo".into()),
                Json::Str("smalllogo.gif".into()),
                options(vec![
                    ("x", Json::Int(10)),
                    ("y", Json::Int(20)),
                    ("width", Json::Int(288)),
                    ("height", Json::Int(142)),
                ]),
            ],
        )
        .first()
        .and_then(|j| j.as_str())
        .expect("image key")
        .to_string();
    assert!(key.starts_with("IMAGE-VDI-"), "{key}");
    assert!(
        window_ops(&c, "image").is_empty(),
        "create must not display: {:?}",
        c.callbacks
    );
    let visicon = c
        .eval_ok("printed-visicon", None, Vec::new())
        .first()
        .and_then(|j| j.as_str())
        .unwrap_or("")
        .to_string();
    assert!(!visicon.contains("logo"), "{visicon}");

    let added = c.eval_ok(
        "add-items-to-exp-window",
        None,
        vec![Json::Str("IMAGE-WIN".into()), Json::Str(key.clone())],
    );
    assert_eq!(added, vec![Json::Bool(true)]);
    let images = window_ops(&c, "image");
    let (display_model, op) = images.last().expect("image display op");
    assert_eq!(display_model.as_deref(), Some("COUNT"));
    assert_eq!(op.get(1).and_then(|x| x.as_str()), Some("IMAGE-WIN"));
    assert_eq!(op.get(2).and_then(|x| x.as_str()), Some(key.as_str()));
    assert_eq!(op.get(3).and_then(|x| x.as_f64()), Some(10.0));
    assert_eq!(op.get(4).and_then(|x| x.as_f64()), Some(20.0));
    assert_eq!(op.get(5).and_then(|x| x.as_str()), Some("smalllogo.gif"));
    assert_eq!(op.get(6).and_then(|x| x.as_f64()), Some(288.0));
    assert_eq!(op.get(7).and_then(|x| x.as_f64()), Some(142.0));

    let visicon = c
        .eval_ok("printed-visicon", None, Vec::new())
        .first()
        .and_then(|j| j.as_str())
        .unwrap_or("")
        .to_string();
    assert!(visicon.contains("IMAGE"), "{visicon}");
    assert!(visicon.contains("logo"), "{visicon}");

    c.eval_ok(
        "remove-items-from-exp-window",
        None,
        vec![Json::Str("IMAGE-WIN".into()), Json::Str(key.clone())],
    );
    assert!(window_ops(&c, "remove")
        .iter()
        .any(|(_, op)| op.get(2).and_then(|x| x.as_str()) == Some(key.as_str())));
    let visicon = c
        .eval_ok("printed-visicon", None, Vec::new())
        .first()
        .and_then(|j| j.as_str())
        .unwrap_or("")
        .to_string();
    assert!(!visicon.contains("logo"), "{visicon}");

    let readded = c.eval_ok(
        "add-items-to-exp-window",
        None,
        vec![Json::Str("IMAGE-WIN".into()), Json::Str(key.clone())],
    );
    assert_eq!(readded, vec![Json::Bool(true)]);
    assert_eq!(
        window_ops(&c, "image")
            .iter()
            .filter(|(_, op)| op.get(2).and_then(|x| x.as_str()) == Some(key.as_str()))
            .count(),
        2
    );
}

#[test]
fn add_image_to_exp_window_dispatches_the_click_action() {
    let addr = server();
    let mut c = Client::connect(addr).expect("connect");
    add_window_handler(&mut c);
    c.add_command("clicked", "clicked");
    c.eval_ok(
        "load-act-r-model",
        None,
        vec![Json::Str(model("tutorial/unit1/count.lisp"))],
    );
    c.eval_ok(
        "open-exp-window",
        None,
        vec![Json::Str("IMAGE-WIN".into()), Json::Null],
    );

    let key = c
        .eval_ok(
            "add-image-to-exp-window",
            None,
            vec![
                Json::Str("IMAGE-WIN".into()),
                Json::Str("brain".into()),
                Json::Str("ref-brain.gif".into()),
                options(vec![
                    ("x", Json::Int(10)),
                    ("y", Json::Int(160)),
                    ("width", Json::Int(128)),
                    ("height", Json::Int(128)),
                    ("action", Json::Str("clicked".into())),
                ]),
            ],
        )
        .first()
        .and_then(|j| j.as_str())
        .expect("image key")
        .to_string();
    assert!(window_ops(&c, "image")
        .iter()
        .any(|(_, op)| op.get(2).and_then(|x| x.as_str()) == Some(key.as_str())));

    // Image centre in window coordinates: (10 + 128/2, 160 + 128/2).
    c.eval_ok(
        "visible-virtual-window-mouse-click",
        None,
        vec![Json::Str("IMAGE-WIN".into()), Json::Int(74), Json::Int(224)],
    );
    c.eval_ok("run", None, vec![Json::Float(1.0)]);
    assert!(
        c.callbacks
            .iter()
            .any(|(name, model, _)| name == "clicked" && model.as_deref() == Some("COUNT")),
        "image click action did not fire: {:?}",
        c.callbacks
    );
}

#[test]
fn modify_window_commands_emit_remove_then_updated_add() {
    let addr = server();
    let mut c = Client::connect(addr).expect("connect");
    add_window_handler(&mut c);
    c.eval_ok(
        "load-act-r-model",
        None,
        vec![Json::Str(model("tutorial/unit1/count.lisp"))],
    );
    c.eval_ok(
        "open-exp-window",
        None,
        vec![Json::Str("MODIFY-WIN".into()), Json::Null],
    );
    c.eval_ok("install-device", None, vec![Json::Str("MODIFY-WIN".into())]);
    let text = c
        .eval_ok(
            "add-text-to-exp-window",
            None,
            vec![
                Json::Str("MODIFY-WIN".into()),
                Json::Str("A".into()),
                options(vec![("x", Json::Int(75)), ("y", Json::Int(100))]),
            ],
        )
        .first()
        .and_then(|j| j.as_str())
        .unwrap()
        .to_string();
    let button = c
        .eval_ok(
            "add-button-to-exp-window",
            None,
            vec![
                Json::Str("MODIFY-WIN".into()),
                options(vec![
                    ("text", Json::Str("Go".into())),
                    ("x", Json::Int(75)),
                    ("y", Json::Int(150)),
                    ("width", Json::Int(60)),
                    ("height", Json::Int(18)),
                ]),
            ],
        )
        .first()
        .and_then(|j| j.as_str())
        .unwrap()
        .to_string();
    let line = c
        .eval_ok(
            "add-line-to-exp-window",
            None,
            vec![
                Json::Str("MODIFY-WIN".into()),
                Json::Arr(vec![Json::Int(20), Json::Int(20)]),
                Json::Arr(vec![Json::Int(60), Json::Int(50)]),
                Json::Str("red".into()),
            ],
        )
        .first()
        .and_then(|j| j.as_str())
        .unwrap()
        .to_string();

    let start = c.callbacks.len();
    c.eval_ok(
        "modify-text-for-exp-window",
        None,
        vec![
            Json::Str(text.clone()),
            options(vec![
                ("text", Json::Str("B".into())),
                ("x", Json::Int(90)),
                ("y", Json::Int(110)),
                ("color", Json::Str("blue".into())),
                ("font-size", Json::Int(14)),
            ]),
        ],
    );
    let ops = recent_window_ops(&c, start);
    assert_eq!(ops[0][0], Json::Str("remove".into()));
    assert_eq!(ops[1][0], Json::Str("text".into()));
    assert_eq!(ops[1][2], Json::Str(text));

    let start = c.callbacks.len();
    c.eval_ok(
        "modify-button-for-exp-window",
        None,
        vec![
            Json::Str(button.clone()),
            options(vec![
                ("x", Json::Int(80)),
                ("y", Json::Int(160)),
                ("width", Json::Int(80)),
                ("height", Json::Int(24)),
                ("color", Json::Str("green".into())),
            ]),
        ],
    );
    let ops = recent_window_ops(&c, start);
    assert_eq!(ops[0][0], Json::Str("remove".into()));
    assert_eq!(ops[1][0], Json::Str("button".into()));
    assert_eq!(ops[1][2], Json::Str(button));

    let start = c.callbacks.len();
    c.eval_ok(
        "modify-line-for-exp-window",
        None,
        vec![
            Json::Str(line.clone()),
            Json::Arr(vec![Json::Int(70), Json::Int(30)]),
            Json::Null,
            Json::Str("blue".into()),
        ],
    );
    let ops = recent_window_ops(&c, start);
    assert_eq!(ops[0][0], Json::Str("remove".into()));
    assert_eq!(ops[1][0], Json::Str("line".into()));
    assert_eq!(ops[1][2], Json::Str(line));
    assert_eq!(ops[1][5], Json::Int(60));
    assert_eq!(ops[1][6], Json::Int(50));
}

#[test]
fn multi_model_windows_are_scoped_by_model() {
    let addr = server();
    let mut c = Client::connect(addr).expect("connect");
    add_window_handler(&mut c);
    c.eval_ok(
        "load-act-r-model",
        None,
        vec![Json::Str(model(
            "examples/multiple-models/unit-1-together-1-mp.lisp",
        ))],
    );

    c.eval_ok(
        "open-exp-window",
        Some("COUNT"),
        vec![Json::Str("COUNT-WIN".into()), Json::Null],
    );
    c.eval_ok(
        "open-exp-window",
        Some("ADDITION"),
        vec![Json::Str("ADDITION-WIN".into()), Json::Null],
    );

    let count_key = c
        .eval_ok(
            "add-text-to-exp-window",
            Some("COUNT"),
            vec![Json::Str("COUNT-WIN".into()), Json::Str("A".into())],
        )
        .first()
        .and_then(|j| j.as_str())
        .expect("count text key")
        .to_string();
    let addition_key = c
        .eval_ok(
            "add-text-to-exp-window",
            Some("ADDITION"),
            vec![Json::Str("ADDITION-WIN".into()), Json::Str("B".into())],
        )
        .first()
        .and_then(|j| j.as_str())
        .expect("addition text key")
        .to_string();

    let opens = window_ops(&c, "open");
    assert!(opens.iter().any(|(m, a)| m.as_deref() == Some("COUNT")
        && a.get(1).and_then(|x| x.as_str()) == Some("COUNT-WIN")));
    assert!(opens.iter().any(|(m, a)| m.as_deref() == Some("ADDITION")
        && a.get(1).and_then(|x| x.as_str()) == Some("ADDITION-WIN")));

    let texts = window_ops(&c, "text");
    assert!(texts.iter().any(|(m, a)| m.as_deref() == Some("COUNT")
        && a.get(1).and_then(|x| x.as_str()) == Some("COUNT-WIN")
        && a.get(2).and_then(|x| x.as_str()) == Some(count_key.as_str())));
    assert!(texts.iter().any(|(m, a)| m.as_deref() == Some("ADDITION")
        && a.get(1).and_then(|x| x.as_str()) == Some("ADDITION-WIN")
        && a.get(2).and_then(|x| x.as_str()) == Some(addition_key.as_str())));

    c.eval_ok(
        "close-exp-window",
        Some("COUNT"),
        vec![Json::Str("COUNT-WIN".into())],
    );
    let closes = window_ops(&c, "close");
    assert!(closes.iter().any(|(m, a)| m.as_deref() == Some("COUNT")
        && a.get(1).and_then(|x| x.as_str()) == Some("COUNT-WIN")));
    assert!(!closes.iter().any(|(m, a)| m.as_deref() == Some("ADDITION")
        && a.get(1).and_then(|x| x.as_str()) == Some("ADDITION-WIN")));

    c.eval_ok(
        "add-text-to-exp-window",
        Some("ADDITION"),
        vec![Json::Str("ADDITION-WIN".into()), Json::Str("C".into())],
    );
    let texts = window_ops(&c, "text");
    assert!(texts.iter().any(|(m, a)| m.as_deref() == Some("ADDITION")
        && a.get(1).and_then(|x| x.as_str()) == Some("ADDITION-WIN")));

    c.eval_ok(
        "close-exp-window",
        Some("ADDITION"),
        vec![Json::Str("ADDITION-WIN".into())],
    );
}

#[test]
fn close_window_by_title_and_close_all_without_a_model_argument() {
    let addr = server();
    let mut c = Client::connect(addr).expect("connect");
    add_window_handler(&mut c);
    c.eval_ok(
        "load-act-r-model",
        None,
        vec![Json::Str(model(
            "examples/multiple-models/unit-1-together-1-mp.lisp",
        ))],
    );
    c.eval_ok(
        "open-exp-window",
        Some("COUNT"),
        vec![Json::Str("COUNT-WIN".into()), Json::Null],
    );
    c.eval_ok(
        "open-exp-window",
        Some("ADDITION"),
        vec![Json::Str("ADDITION-WIN".into()), Json::Null],
    );

    // The Environment sends the title with no model argument. Close the
    // non-current model's window by title.
    c.eval_ok(
        "close-exp-window",
        None,
        vec![Json::Str("COUNT-WIN".into())],
    );
    let closes = window_ops(&c, "close");
    assert!(closes.iter().any(|(m, a)| m.as_deref() == Some("COUNT")
        && a.get(1).and_then(|x| x.as_str()) == Some("COUNT-WIN")));
    assert!(!closes.iter().any(|(m, a)| m.as_deref() == Some("ADDITION")
        && a.get(1).and_then(|x| x.as_str()) == Some("ADDITION-WIN")));

    c.eval_ok("close-all-exp-windows", None, Vec::new());
    let closes = window_ops(&c, "close");
    assert!(closes.iter().any(|(m, a)| m.as_deref() == Some("ADDITION")
        && a.get(1).and_then(|x| x.as_str()) == Some("ADDITION-WIN")));
}

#[test]
fn multi_model_clear_all_closes_each_model_window() {
    let addr = server();
    let mut c = Client::connect(addr).expect("connect");
    add_window_handler(&mut c);
    c.eval_ok(
        "load-act-r-model",
        None,
        vec![Json::Str(model(
            "examples/multiple-models/unit-1-together-1-mp.lisp",
        ))],
    );
    c.eval_ok(
        "open-exp-window",
        Some("COUNT"),
        vec![Json::Str("COUNT-WIN".into()), Json::Null],
    );
    c.eval_ok(
        "open-exp-window",
        Some("ADDITION"),
        vec![Json::Str("ADDITION-WIN".into()), Json::Null],
    );

    c.eval_ok("clear-all", None, Vec::new());
    let closes = window_ops(&c, "close");
    assert!(closes.iter().any(|(m, _)| m.as_deref() == Some("COUNT")));
    assert!(closes.iter().any(|(m, _)| m.as_deref() == Some("ADDITION")));
}

#[test]
fn multi_model_window_click_dispatches_the_owning_models_action() {
    let addr = server();
    let mut c = Client::connect(addr).expect("connect");
    add_window_handler(&mut c);
    c.add_command("clicked", "clicked");
    c.eval_ok(
        "load-act-r-model",
        None,
        vec![Json::Str(model(
            "examples/multiple-models/unit-1-together-1-mp.lisp",
        ))],
    );
    c.eval_ok(
        "open-exp-window",
        Some("COUNT"),
        vec![Json::Str("COUNT-WIN".into()), Json::Null],
    );
    c.eval_ok(
        "add-button-to-exp-window",
        Some("COUNT"),
        vec![
            Json::Str("COUNT-WIN".into()),
            options(vec![
                ("text", Json::Str("A".into())),
                ("x", Json::Int(0)),
                ("y", Json::Int(0)),
                ("width", Json::Int(75)),
                ("height", Json::Int(20)),
                ("action", Json::Str("clicked".into())),
            ]),
        ],
    );
    assert_eq!(
        c.eval_ok("current-model", None, Vec::new()),
        vec![Json::Str("ADDITION".into())]
    );

    c.eval_ok(
        "visible-virtual-window-mouse-click",
        None,
        vec![Json::Str("COUNT-WIN".into()), Json::Int(37), Json::Int(9)],
    );
    assert!(
        c.callbacks
            .iter()
            .any(|(name, model, _)| { name == "clicked" && model.as_deref() == Some("COUNT") }),
        "click action did not fire without a run or target COUNT: {:?}",
        c.callbacks
    );
    c.eval_ok("run", None, vec![Json::Float(2.0)]);
    assert!(
        c.callbacks
            .iter()
            .any(|(name, model, _)| { name == "clicked" && model.as_deref() == Some("COUNT") }),
        "click action did not target COUNT: {:?}",
        c.callbacks
    );
}

#[test]
fn window_button_builtin_action_dispatches_without_a_run() {
    let addr = server();
    let mut c = Client::connect(addr).expect("connect");
    add_window_handler(&mut c);
    c.eval_ok(
        "load-act-r-model",
        None,
        vec![Json::Str(model("tutorial/unit1/count.lisp"))],
    );
    c.eval_ok(
        "open-exp-window",
        None,
        vec![Json::Str("CLOSE-WIN".into()), Json::Null],
    );
    c.eval_ok(
        "add-button-to-exp-window",
        None,
        vec![
            Json::Str("CLOSE-WIN".into()),
            options(vec![
                ("text", Json::Str("Close".into())),
                ("x", Json::Int(0)),
                ("y", Json::Int(0)),
                ("width", Json::Int(75)),
                ("height", Json::Int(20)),
                ("action", Json::Str("close-exp-window".into())),
            ]),
        ],
    );
    c.eval_ok(
        "visible-virtual-window-mouse-click",
        None,
        vec![Json::Str("CLOSE-WIN".into()), Json::Int(37), Json::Int(9)],
    );
    assert!(
        !window_ops(&c, "close").is_empty(),
        "button action did not close the window: {:?}",
        c.callbacks
    );
}

#[test]
fn single_model_window_uses_the_current_model() {
    let addr = server();
    let mut c = Client::connect(addr).expect("connect");
    add_window_handler(&mut c);
    c.eval_ok(
        "load-act-r-model",
        None,
        vec![Json::Str(model("tutorial/unit1/count.lisp"))],
    );
    c.eval_ok(
        "open-exp-window",
        None,
        vec![Json::Str("COUNT-WIN".into()), Json::Null],
    );
    c.eval_ok(
        "add-text-to-exp-window",
        None,
        vec![Json::Str("COUNT-WIN".into()), Json::Str("A".into())],
    );

    assert!(window_ops(&c, "open")
        .iter()
        .any(|(model, args)| model.as_deref() == Some("COUNT")
            && args.get(1).and_then(|x| x.as_str()) == Some("COUNT-WIN")));
    assert!(window_ops(&c, "text")
        .iter()
        .any(|(model, args)| model.as_deref() == Some("COUNT")
            && args.get(1).and_then(|x| x.as_str()) == Some("COUNT-WIN")));

    c.eval_ok(
        "close-exp-window",
        None,
        vec![Json::Str("COUNT-WIN".into())],
    );
    assert!(window_ops(&c, "close")
        .iter()
        .any(|(model, args)| model.as_deref() == Some("COUNT")
            && args.get(1).and_then(|x| x.as_str()) == Some("COUNT-WIN")));
}
