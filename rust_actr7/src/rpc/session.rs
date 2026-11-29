//! RPC session: the command registry plus driving the Rust engine in response
//! to `evaluate <name> <args>` calls from a client.
//!
//! The registry mirrors ACT-R's `dispatcher-command-table`
//! (`framework/dispatcher.lisp:816`): a name maps to a handler plus
//! before/after/simple monitors. Built-in handlers are implemented here; a
//! command the *client* owns (`actr.add_command`) is a `Remote` entry the
//! server invokes by sending an `evaluate` callback back over the wire.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::rc::Rc;

use super::builtin_docs::builtin_doc;
use super::remote_module::{self, ModuleHost};
use crate::engine::module::{ChunkSpecTable, ModuleFactory, ModuleSet};
use crate::engine::{
    DeviceSetup, Engine, EngineError, EventHook, EventView, HookValue, NewChunk, PpmHookFn,
    PreResult, Prio, ProductionGraphMode, StepperSnapshot, TraceKind, WindowAddError,
    WindowItemDef,
};
use crate::json::Json;
use crate::model::{self, ChunkDesc, Model, UserDefun};
use crate::sexpr::Sexp;
use crate::trace::Out;

/// Where a command's underlying function lives.
#[derive(Debug, Clone, PartialEq)]
pub enum Owner {
    /// Implemented in the Rust engine.
    Builtin,
    /// No underlying function (a pure monitor / placeholder).
    None,
    /// Owned by a remote client; the server calls back into it.
    Remote { local_name: Option<String> },
}

/// A registered command (`add-command`, `framework/dispatcher.lisp:957`).
#[derive(Debug, Clone)]
pub struct Command {
    pub owner: Owner,
    pub before: Vec<String>,
    pub after: Vec<String>,
    pub simple: Vec<String>,
    /// The documentation string supplied by `add`.
    pub doc: String,
    /// The connection name that added it (`add`, `set-name`), if any.
    pub connection: Option<String>,
}

impl Command {
    fn builtin(doc: &str) -> Command {
        Command {
            owner: Owner::Builtin,
            before: Vec::new(),
            after: Vec::new(),
            simple: Vec::new(),
            doc: doc.to_string(),
            connection: None,
        }
    }
}

/// The names the Rust engine implements (`evaluate` dispatches to
/// [`Session::invoke`]). Mirrors the client stubs in
/// `tutorial/lisp/remote-actr-connection.lisp` as they are implemented.
pub const BUILTINS: &[&str] = &[
    "run",
    "run-full-time",
    "run-until-time",
    "run-n-events",
    "step-once",
    "reset",
    "reload",
    "clear-all",
    "load-act-r-model",
    "load-act-r-code",
    "add-act-r-command",
    "remove-act-r-command",
    "define-module",
    "undefine-module",
    "start-pipe-connection",
    "goal-focus",
    "mod-focus",
    "set-parameter-value",
    "get-parameter-value",
    "set-system-parameter-value",
    "get-system-parameter-value",
    "current-model",
    "set-current-model",
    "mp-models",
    "creating-model",
    "deleting-model",
    "run-start",
    "run-stop",
    "reset-start",
    "reset-step1",
    "clear-all-start",
    "start-stepper",
    "stop-stepper",
    "step-stepper",
    "update-stepper",
    "set-stepper-ready",
    "set-stepper-tutoring",
    "set-stepper-step-all",
    "new-symbol",
    "mp-time",
    "mp-time-ms",
    "model-output",
    "command-output",
    "print-warning",
    "model-warning",
    "act-r-output",
    "buffer-chunk",
    "buffer-status",
    "buffer-read",
    "buffer-slot-value",
    "clear-buffer",
    "set-buffer-failure",
    "set-buffer-chunk",
    "mod-chunk",
    "mod-buffer-chunk",
    "extend-possible-slots",
    "schedule-event-relative",
    "schedule-event-now",
    "schedule-event",
    "schedule-break",
    "schedule-break-relative",
    "schedule-set-buffer-chunk",
    "schedule-mod-buffer-chunk",
    "schedule-event-after-module",
    "delete-event",
    "add-dm",
    "add-dm-fct",
    "define-chunks",
    "define-chunks-fct",
    "extend-chunks",
    "find-matching-chunks",
    "merge-chunks",
    "chunk-not-storable",
    "make-chunk-immutable",
    "define-chunk-spec",
    "chunk-spec-to-chunk-def",
    "chunk-type",
    "dm",
    "sdm",
    "pprint-chunks",
    "pprint-chunks-fct",
    "print-dm-finsts",
    "print-activation-trace",
    "print-chunk-activation-trace",
    "saved-activation-history",
    // Environment viewers (`environment/environment-cmds.lisp` + the
    // `printed-*`/`all-productions`/`buffers`/`chunks` families).
    "act-r-version",
    "all-productions",
    "buffers",
    "chunks",
    "model-buffers",
    "multi-buffer-p",
    "get-m-buffer-chunks",
    "used-production-buffers",
    "chunk-filled-slots-list",
    "printed-chunk",
    "dm-slot-filters",
    "filter-dm-chunks",
    "dm-chunk-details",
    "dm-whynot-text",
    "production-details",
    "whynot-text",
    "printed-visicon",
    "printed-audicon",
    "printed-buffer-chunk",
    "printed-buffer-status",
    "production-graph",
    "production-graph-all",
    "production-graph-freq",
    "production-graph-cycles",
    "production-graph-u-cycles",
    "production-graph-runs",
    "production-graph-u-runs",
    "production-graph-utility",
    "sorted-module-names",
    "modules-with-parameters",
    "modules-parameters",
    "printed-parameter-details",
    "whynot",
    "whynot-dm",
    "print-conflict-tree",
    "simulate-retrieval-request",
    "mp-show-queue",
    "mp-queue-text",
    "chunk-p",
    "chunk-copied-from",
    "chunk-slot-value",
    "set-chunk-slot-value",
    "copy-chunk",
    "delete-chunk",
    "purge-chunk",
    "act-r-random",
    "permute-list",
    "get-time",
    "release-chunk-spec-id",
    "add-command",
    "remove-command",
    "monitor-command",
    "remove-command-monitor",
    "check",
    "record-history",
    "stop-recording-history",
    "history-data-available",
    "start-incremental-history-data",
    "get-incremental-history-data",
    "save-history-data",
    "predict-bold-response",
    "sgp",
    "spp",
    "sdp",
    "no-output",
    "pp",
    "p",
    "delete-production",
    // Device / vision / motor.
    "add-visicon-features",
    "modify-visicon-features",
    "delete-visicon-features",
    "delete-all-visicon-features",
    "print-visicon",
    "set-visual-center-point",
    "new-tone-sound",
    "new-ongoing-sound",
    "end-ongoing-sound",
    "print-audicon",
    "new-word-sound",
    "new-digit-sound",
    "get-articulation-time",
    "register-articulation-time",
    "get-syllable-count",
    "register-syllable-count",
    "remove-syllable-count",
    "pbreak",
    "punbreak",
    "trigger-reward",
    "pdisable",
    "penable",
    "correlation",
    "mean-deviation",
    "clear-exp-window",
    "create-text-for-exp-window",
    "add-text-to-exp-window",
    "create-line-for-exp-window",
    "add-line-to-exp-window",
    "create-button-for-exp-window",
    "add-button-to-exp-window",
    "add-image-to-exp-window",
    "create-image-for-exp-window",
    "add-items-to-exp-window",
    "remove-items-from-exp-window",
    "modify-text-for-exp-window",
    "modify-button-for-exp-window",
    "modify-line-for-exp-window",
    "open-exp-window",
    "close-exp-window",
    "close-all-exp-windows",
    "select-exp-window",
    "add-virtual-window-handler",
    "remove-virtual-window-handler",
    "visible-virtual-window-mouse-click",
    "install-device",
    "process-events",
    "visible-virtuals-available?",
    "start-hand-at-mouse",
    // The model's own command output: the motor module calls these, and a
    // task monitors them (`monitor-command "output-key" â€¦`). The engine
    // records each press and the server dispatches it to its monitors.
    "output-key",
    "output-speech",
    "release-key",
    // The four trace streams (`framework/printing.lisp`); their monitors are
    // what actually receive output (the Rust engine already formatted it).
    "model-trace",
    "command-trace",
    "warning-trace",
    "general-trace",
];

/// Built-in model-body commands a remote client may replace (`RPC-MODULES-WORK.md`
/// §5.5). Everything else in [`BUILTINS`] stays internal.
pub const OVERRIDABLE_BUILTINS: &[&str] = &["add-dm", "dm", "sdp", "goal-focus", "mod-focus"];

fn is_overridable_builtin(name: &str) -> bool {
    OVERRIDABLE_BUILTINS.contains(&name)
}

/// A remote (client-owned) command the server can invoke by name.
pub trait Remote {
    fn call(
        &mut self,
        name: &str,
        model: Option<&str>,
        args: Vec<Json>,
    ) -> Result<Vec<Json>, String>;

    /// Invoke a client-owned command belonging to `owner`.
    ///
    /// Single-client backends can use the default; the shared server overrides
    /// it to route a command to the connection that registered it.
    fn call_from(
        &mut self,
        _owner: Option<&str>,
        name: &str,
        model: Option<&str>,
        args: Vec<Json>,
    ) -> Result<Vec<Json>, String> {
        self.call(name, model, args)
    }

    /// A synchronous host for remote module data callbacks.
    ///
    /// Only RPC connections provide one; in-process loaders and test remotes
    /// leave it `None`.
    fn module_host(&self) -> Option<Rc<dyn ModuleHost>> {
        None
    }

    /// The stable connection key that owns remote module factories.
    fn connection_key(&self) -> Option<String> {
        None
    }

    /// Whether load-time callbacks must be dispatched by the server after the
    /// engine is built (they may issue nested ACT-R commands).
    fn defer_load_dispatch(&self) -> bool {
        false
    }
}

/// A remote target used by loaders without an RPC client (in-memory or
/// filesystem loads that have no overriding command).
struct NullRemote;

impl Remote for NullRemote {
    fn call(
        &mut self,
        _name: &str,
        _model: Option<&str>,
        _args: Vec<Json>,
    ) -> Result<Vec<Json>, String> {
        Ok(vec![Json::Null])
    }
}

/// Which model-body commands have been overridden by a remote client. Only
/// these actions are dispatched through the command registry; everything else
/// stays on the static model-load fast path.
#[derive(Debug, Clone, Copy, Default)]
struct LoadDispatchPolicy {
    add_dm: bool,
    define_chunks: bool,
    merge_chunks: bool,
    goal_focus: bool,
}

impl LoadDispatchPolicy {
    fn any(&self) -> bool {
        self.add_dm || self.define_chunks || self.merge_chunks || self.goal_focus
    }

    fn enabled(&self, command: &str) -> bool {
        match command.to_ascii_uppercase().as_str() {
            "ADD-DM" => self.add_dm,
            "DEFINE-CHUNKS" => self.define_chunks,
            "MERGE-CHUNKS" => self.merge_chunks,
            "GOAL-FOCUS" => self.goal_focus,
            _ => false,
        }
    }
}

/// Load actions that must be dispatched from the server after the model's
/// engine is built, so remote callbacks can issue nested commands.
#[derive(Debug, Clone)]
pub struct PendingLoadDispatch {
    pub model: String,
    pub actions: Vec<(String, Vec<Json>)>,
    pub previous_current: Option<String>,
}

/// A chunk parameter defined by the remote `extend-chunks` command.
#[derive(Debug, Clone, Default)]
struct ChunkParamDef {
    default_value: Json,
    merge_value: Option<String>,
}

/// Values and flags attached to one named chunk.
#[derive(Debug, Clone, Default)]
struct ChunkMeta {
    params: BTreeMap<String, Json>,
    immutable: bool,
    not_storable: bool,
}

/// An inactive model engine owned by the session.
struct NamedEngine {
    name: String,
    engine: Engine,
}

/// A live RPC session: the selected model plus the other loaded models.
pub struct Session {
    model_files: Vec<String>,
    /// The last file that defined a model, for the Environment's Reload.
    last_model_file: Option<String>,
    defs: Vec<Model>,
    /// Source path for each entry of `defs` (None for in-memory builds).
    def_sources: Vec<Option<String>>,
    user_fns: std::collections::HashMap<String, UserDefun>,
    user_vars: std::collections::HashMap<String, Sexp>,
    commands: BTreeMap<String, Command>,
    /// Allowlisted built-ins removed by a client, kept so removing a remote
    /// replacement can restore the original handler.
    removed_builtins: BTreeMap<String, Command>,
    /// The selected model's live engine.
    engine: Option<Engine>,
    /// All non-selected model engines, in load order.
    inactive: Vec<NamedEngine>,
    /// Embedder `:sim-hook` (Python/JS callback), applied to every engine.
    sim_hook: Option<Rc<dyn Fn(&HookValue, &HookValue) -> Option<f32>>>,
    /// Embedder `:ppm-hook` (Python/JS callback), applied to every engine.
    ppm_hook: Option<PpmHookFn>,
    /// Model order for `mp-models` and the Environment menu.
    model_order: Vec<String>,
    /// Regression-harness compatibility: each model-bearing file replaces the
    /// previously loaded model set.
    load_replaces_models: bool,
    shared_seq: Rc<Cell<u64>>,
    global_trace: Vec<String>,
    global_trace_kinds: Vec<TraceKind>,
    global_trace_levels: Vec<Out>,
    global_trace_pos: usize,
    global_time_ms: i64,
    global_run_events: u64,
    current_model: Option<String>,
    trace_pos: usize,
    seed: (u64, u64),
    /// `(new-symbol â€¦)` counter, as in ACT-R's `new-symbol`.
    symbol_count: u64,
    /// `set-system-parameter-value` settings (`:starting-parameters`, â€¦),
    /// re-applied on reset (`central-parameters.lisp:140`).
    system_params: std::collections::BTreeMap<String, Json>,
    /// A `:testing-function` that lives on the client, deferred to the
    /// connection layer (`model-tester.cl:485`). See `invoke_testing_fn`.
    pending_testing_fn: Option<String>,
    /// Signals (`reset-start`, `reset-step1`, ...) generated by a command and
    /// delivered by the server once the session borrow is released.
    pending_signals: Vec<(String, Option<String>, Vec<Json>)>,
    /// The Environment stepper session, if one is open.
    stepper: Option<Stepper>,
    /// The scripted device the engine is built with (empty by default).
    device: DeviceSetup,
    /// Custom module factories; every model engine gets fresh instances.
    module_factories: Vec<Box<dyn ModuleFactory>>,
    /// Connections that owned module factories when they disconnected while a
    /// model was loaded. Their factories are pruned after the last model goes.
    stale_module_connections: BTreeSet<String>,
    /// Session-scoped chunk-spec IDs shared with every engine.
    chunk_specs: Rc<RefCell<ChunkSpecTable>>,
    /// External id assigned to each RPC-scheduled event.
    next_event_id: i64,
    /// Model-body load actions waiting for the server to dispatch them with
    /// the session borrow released.
    pending_load_dispatches: Vec<PendingLoadDispatch>,
    /// Built-in modules removed by `undefine-module` (`goal`, `declarative`).
    suppressed_builtin_modules: BTreeSet<String>,
    /// Chunk parameters created by `extend-chunks`, keyed by lowercase name.
    chunk_param_defs: BTreeMap<String, ChunkParamDef>,
    /// Per-model, per-chunk parameter values and flags, keyed by uppercase
    /// model name and canonical chunk name.
    chunk_meta: BTreeMap<(String, String), ChunkMeta>,
    /// Generated `chunk-<param>` / `set-chunk-<param>` command names mapped to
    /// the parameter and whether the command is a setter.
    chunk_param_commands: BTreeMap<String, (String, bool)>,
    /// Models that installed a speech/microphone device. A runtime engine
    /// rebuild must restore this flag, as `define-chunks` does not uninstall
    /// the device in ACT-R.
    speech_models: std::collections::HashSet<String>,
    /// Client commands registered to display visible-virtual windows
    /// (`add-virtual-window-handler`, `tools/visible-virtual.lisp:469`).
    vwin_handlers: Vec<String>,
    /// Experiment windows currently displayed, keyed by model name. A model
    /// has at most one live window; the engine owns the window contents.
    windows: HashMap<String, VisWindow>,
    /// Names passed to `record-history` (uppercased); `TRACE-HISTORY` makes
    /// [`Session::take_trace`] also accumulate lines for the history stream.
    hist_recording: std::collections::BTreeSet<String>,
    /// Trace lines recorded while `trace-history` is enabled, with the detail
    /// level and model needed by the Environment's history filter.
    hist_trace: Vec<TraceHistoryRecord>,
    /// In-progress `start-incremental-history-data` jobs.
    hist_jobs: std::collections::HashMap<u64, HistJob>,
    hist_next_id: u64,
}

#[derive(Debug, Clone)]
struct TraceHistoryRecord {
    line: String,
    level: Out,
    model: String,
}

/// An incremental-history transfer: the JSON chunks still to hand out.
struct HistJob {
    chunks: Vec<String>,
    next: usize,
    /// A saved file's metadata comment, JSON-encoded and returned by the
    /// first `get-incremental-history-data` call (the Tcl load path).
    comment: Option<String>,
}

/// A visible-virtual window the Environment is displaying.
#[derive(Debug, Clone)]
struct VisWindow {
    title: String,
    x: i64,
    y: i64,
    // Sent to the handler in the `open` op; kept here for future hit-testing.
    #[allow(dead_code)]
    width: i64,
    #[allow(dead_code)]
    height: i64,
    handlers: Vec<String>,
    items: Vec<String>,
}

/// Mutable state shared between a [`Session`] and its installed event hook.
#[derive(Default)]
struct StepperShared {
    ready: bool,
    step_all: bool,
    tutoring: bool,
    skip_type: Option<String>,
    skip_value: Option<String>,
    skip_time_ms: Option<i64>,
    /// The paused event is allowed to execute (the user pressed Step).
    approved: bool,
    /// The approved event is the next one the engine executes.
    stepped_pending: bool,
    paused: Option<EventView>,
    paused_model: Option<String>,
    pause_reported: bool,
    pause_desc: Option<String>,
    pending_step_desc: Option<String>,
    stepped: Option<EventView>,
    stepped_model: Option<String>,
    last_step_desc: Option<String>,
    update_ready: bool,
    yielded: bool,
    abort_run: bool,
}

impl StepperShared {
    fn should_pause(&self, ev: &EventView) -> bool {
        if self.step_all {
            return true;
        }
        if let Some(kind) = &self.skip_type {
            if !(ev.shown && ev.trace_on) {
                return false;
            }
            return match kind.as_str() {
                "production" => {
                    (ev.action == "production-selected" || ev.action == "production-fired")
                        && self.skip_value.as_deref().is_some_and(|v| {
                            ev.production
                                .as_deref()
                                .is_some_and(|p| p.eq_ignore_ascii_case(v))
                        })
                }
                "time" => self.skip_time_ms.is_some_and(|t| ev.time_ms >= t),
                "module" => self
                    .skip_value
                    .as_deref()
                    .is_some_and(|v| ev.module.eq_ignore_ascii_case(v)),
                _ => false,
            };
        }
        (ev.shown && ev.trace_on)
            || (self.tutoring
                && matches!(
                    ev.action.as_str(),
                    "production-selected" | "conflict-resolution" | "start-retrieval"
                ))
    }
}

struct StepperHook {
    shared: Rc<RefCell<StepperShared>>,
    model: String,
}

impl EventHook for StepperHook {
    fn pre(&mut self, ev: &EventView) -> PreResult {
        let mut s = self.shared.borrow_mut();
        if s.approved {
            s.approved = false;
            s.stepped_pending = true;
            return PreResult::CONTINUE;
        }
        if s.should_pause(ev) {
            s.paused = Some(ev.clone());
            s.paused_model = Some(self.model.clone());
            s.pause_reported = false;
            return PreResult::BREAK;
        }
        PreResult::CONTINUE
    }

    fn post(&mut self, _line: &str, ev: &EventView) {
        let mut s = self.shared.borrow_mut();
        if s.stepped_pending {
            s.stepped_pending = false;
            s.stepped = Some(ev.clone());
            s.stepped_model = Some(self.model.clone());
            s.last_step_desc = s.pending_step_desc.take();
            s.update_ready = true;
            s.yielded = true;
        }
    }

    fn take_yield(&mut self) -> bool {
        let mut s = self.shared.borrow_mut();
        let y = s.yielded;
        s.yielded = false;
        y
    }
}

struct Stepper {
    id: String,
    next_cmd: String,
    update_cmd: String,
    shared: Rc<RefCell<StepperShared>>,
    snapshot: Option<StepperSnapshot>,
    last_action: String,
}

/// The Tcl Environment sends the literal string `"nil"` as its "no model
/// selected" sentinel (`new-server.tcl:292`, `currently_selected_model`), and
/// its JSON encoder leaves `"nil"` as a string. Treat it (and an empty name)
/// like the absent/JSON-null model so a command runs against the current model
/// instead of trying to activate a model literally named `nil`.
fn normalize_model_name(model: Option<&str>) -> Option<&str> {
    model.filter(|m| !m.is_empty() && !m.eq_ignore_ascii_case("nil"))
}

/// Why one [`Session::run_slice_reason`] call returned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunStop {
    Finished,
    /// The slice hit its event budget; the run is still in progress.
    Continue,
    DeviceAction,
    /// A model-fired command's client monitor must be drained before the next
    /// event (for example `output-key` clearing the window).
    FiredCommand,
    /// A deferred remote-module callback must be drained before the next event.
    ModuleCallback,
    StepperPause,
    StepperUpdate,
}

impl Session {
    pub fn new(seed: (u64, u64)) -> Session {
        let mut commands = BTreeMap::new();
        for name in BUILTINS {
            let doc = builtin_doc(name).unwrap_or("Built-in ACT-R command.");
            commands.insert((*name).to_string(), Command::builtin(doc));
        }
        // The vendored simple_declarative.py calls the warning command with
        // an underscore; keep the Lisp spelling plus this compatibility alias.
        commands.insert(
            "model_warning".to_string(),
            Command::builtin("Send a string to the ACT-R warning-trace."),
        );
        Session {
            model_files: Vec::new(),
            last_model_file: None,
            defs: Vec::new(),
            def_sources: Vec::new(),
            user_fns: Default::default(),
            user_vars: Default::default(),
            commands,
            removed_builtins: BTreeMap::new(),
            engine: None,
            inactive: Vec::new(),
            sim_hook: None,
            ppm_hook: None,
            model_order: Vec::new(),
            load_replaces_models: false,
            shared_seq: Rc::new(Cell::new(0)),
            global_trace: Vec::new(),
            global_trace_kinds: Vec::new(),
            global_trace_levels: Vec::new(),
            global_trace_pos: 0,
            global_time_ms: 0,
            global_run_events: 0,
            current_model: None,
            trace_pos: 0,
            seed,
            symbol_count: 0,
            system_params: Default::default(),
            pending_testing_fn: None,
            pending_signals: Vec::new(),
            stepper: None,
            device: DeviceSetup::default(),
            module_factories: Vec::new(),
            stale_module_connections: BTreeSet::new(),
            chunk_specs: Rc::new(RefCell::new(ChunkSpecTable::default())),
            next_event_id: 0,
            pending_load_dispatches: Vec::new(),
            suppressed_builtin_modules: BTreeSet::new(),
            chunk_param_defs: BTreeMap::new(),
            chunk_meta: BTreeMap::new(),
            chunk_param_commands: BTreeMap::new(),
            speech_models: Default::default(),
            vwin_handlers: Vec::new(),
            windows: HashMap::new(),
            hist_recording: Default::default(),
            hist_trace: Vec::new(),
            hist_jobs: Default::default(),
            hist_next_id: 0,
        }
    }

    /// Register a module factory. Mirrors `define-module`'s restriction: it may
    /// only be called while no model is defined, and names are unique.
    pub fn add_module_factory(&mut self, factory: Box<dyn ModuleFactory>) -> Result<(), String> {
        if self.models_loaded() {
            return Err(
                "cannot define a module when a model is loaded; call clear-all first".into(),
            );
        }
        self.prune_stale_module_factories();
        let name = factory.name();
        if self
            .module_factories
            .iter()
            .any(|existing| existing.name().eq_ignore_ascii_case(&name))
        {
            return Err(format!(
                "Module {} already exists and cannot be redefined; delete it with undefine-module first.",
                name.to_uppercase()
            ));
        }
        self.module_factories.push(factory);
        Ok(())
    }

    /// Remove a registered module factory. Built-in modules are not factories
    /// yet, so `goal`/`declarative` return the Lisp warning shape until M6.
    pub fn remove_module_factory(&mut self, name: &str) -> Result<(), String> {
        if self.models_loaded() {
            return Err("Cannot delete a module when there are models defined.".into());
        }
        let Some(index) = self
            .module_factories
            .iter()
            .position(|factory| factory.name().eq_ignore_ascii_case(name))
        else {
            if name.eq_ignore_ascii_case("goal") || name.eq_ignore_ascii_case("declarative") {
                self.suppressed_builtin_modules
                    .insert(name.to_ascii_lowercase());
                return Ok(());
            }
            return Err(format!(
                "{name} is not the name of a currently defined module."
            ));
        };
        self.module_factories.remove(index);
        Ok(())
    }

    /// Built-in modules currently replaced/removed by `undefine-module`.
    pub fn suppressed_builtin_modules(&self) -> &BTreeSet<String> {
        &self.suppressed_builtin_modules
    }

    fn prune_stale_module_factories(&mut self) {
        if self.models_loaded() || self.stale_module_connections.is_empty() {
            return;
        }
        let stale = std::mem::take(&mut self.stale_module_connections);
        self.module_factories.retain(|factory| {
            factory
                .connection()
                .map(|connection| !stale.contains(&connection))
                .unwrap_or(true)
        });
    }

    pub fn module_set(&self) -> ModuleSet {
        ModuleSet::new(
            self.module_factories
                .iter()
                .map(|factory| factory.describe())
                .collect(),
        )
    }

    /// Kept for the regression harness call sites; multi-model is now allowed.
    pub fn set_multi_model_allowed(&mut self, _allowed: bool) {}

    pub fn set_load_replaces_models(&mut self, replace: bool) {
        self.load_replaces_models = replace;
    }

    fn prepare_model_load(&mut self) {
        if !self.load_replaces_models || self.model_order.is_empty() {
            return;
        }
        for name in self.model_order.clone() {
            self.remove_model(&name);
        }
        self.rebuild_global_trace();
    }

    fn engine_for(&self, name: &str) -> Option<&Engine> {
        if self.current_model.as_deref() == Some(name) {
            self.engine.as_ref()
        } else {
            self.inactive
                .iter()
                .find(|m| m.name.eq_ignore_ascii_case(name))
                .map(|m| &m.engine)
        }
    }

    fn engine_mut_for(&mut self, name: &str) -> Option<&mut Engine> {
        if self
            .current_model
            .as_deref()
            .is_some_and(|n| n.eq_ignore_ascii_case(name))
        {
            self.engine.as_mut()
        } else {
            self.inactive
                .iter_mut()
                .find(|m| m.name.eq_ignore_ascii_case(name))
                .map(|m| &mut m.engine)
        }
    }

    fn current_def_mut(&mut self) -> Option<&mut Model> {
        let name = self.current_model.clone()?;
        self.defs
            .iter_mut()
            .find(|d| d.name.eq_ignore_ascii_case(&name))
    }

    fn make_engine(&self, def: &Model, defer_tertiary: bool) -> Result<Engine, String> {
        let modules: Vec<Box<dyn crate::engine::module::Module>> = self
            .module_factories
            .iter()
            .map(|factory| factory.create())
            .collect();
        let mut eng = Engine::with_module_instances_deferred_tertiary(
            def.clone(),
            self.seed,
            0.0,
            self.device.clone(),
            crate::trace::MODULE_WIDTH,
            modules,
            defer_tertiary,
        )
        .map_err(|e| e.to_string())?;
        let multi_model = self.model_order.len() > 1
            || self
                .model_order
                .iter()
                .any(|name| !name.eq_ignore_ascii_case(&def.name));
        eng.set_multi_model(multi_model);
        if self
            .speech_models
            .iter()
            .any(|name| name.eq_ignore_ascii_case(&def.name))
        {
            eng.set_speech_device(true);
        }
        eng.set_user_fns(self.user_fns.clone());
        eng.set_user_vars(self.user_vars.clone());
        eng.set_sim_hook(self.sim_hook.clone());
        eng.set_ppm_hook(self.ppm_hook.clone());
        eng.use_shared_sequence(self.shared_seq.clone());
        eng.apply_model_commands().map_err(|e| e.to_string())?;
        if self.has_any_trace_monitor() {
            eng.replay_model_outputs();
            eng.warn_invalid_goals();
            eng.warn_invalid_hooks();
            eng.warn_invalid_scheduled_commands();
            eng.warn_missing_model_commands();
            eng.replay_reset_warnings();
        }
        if let Some(st) = &self.stepper {
            eng.set_event_hook(Some(Box::new(StepperHook {
                shared: st.shared.clone(),
                model: def.name.clone(),
            })));
        }
        eng.set_chunk_spec_table(self.chunk_specs.clone());
        Ok(eng)
    }

    fn sync_multi_model_flags(&mut self) {
        let multi = self.model_order.len() > 1;
        if let Some(engine) = self.engine.as_mut() {
            engine.set_multi_model(multi);
        }
        for model in &mut self.inactive {
            model.engine.set_multi_model(multi);
        }
    }

    fn install_stepper_hook(&mut self, name: &str, eng: &mut Engine) {
        if let Some(st) = &self.stepper {
            eng.set_event_hook(Some(Box::new(StepperHook {
                shared: st.shared.clone(),
                model: name.to_string(),
            })));
        }
    }

    fn goal_buffer_owned(&self) -> bool {
        self.module_set().descriptors().iter().any(|descriptor| {
            descriptor
                .buffers
                .iter()
                .any(|buffer| buffer.name.eq_ignore_ascii_case("GOAL"))
        })
    }

    /// `(model, canonical chunk)` key for external chunk metadata.
    fn chunk_meta_key(&self, chunk: &str) -> Option<(String, String)> {
        let model = self.current_model.as_ref()?.to_uppercase();
        let canonical = self.engine.as_ref()?.canonical_chunk_name_rpc(chunk)?;
        Some((model, canonical))
    }

    fn chunk_meta(&self, chunk: &str) -> Option<&ChunkMeta> {
        let key = self.chunk_meta_key(chunk)?;
        self.chunk_meta.get(&key)
    }

    fn chunk_meta_mut(&mut self, chunk: &str) -> Option<&mut ChunkMeta> {
        let key = self.chunk_meta_key(chunk)?;
        Some(self.chunk_meta.entry(key).or_default())
    }

    fn chunk_param_value(&self, chunk: &str, param: &str) -> Option<Json> {
        self.chunk_meta(chunk)
            .and_then(|meta| meta.params.get(param).cloned())
            .or_else(|| {
                self.chunk_param_defs
                    .get(param)
                    .map(|def| def.default_value.clone())
            })
    }

    fn clear_chunk_meta_for_model(&mut self, model: &str) {
        let model = model.to_uppercase();
        self.chunk_meta
            .retain(|(owner, _), _| !owner.eq_ignore_ascii_case(&model));
    }

    fn extend_chunks_cmd(&mut self, args: &[Json]) -> Result<Vec<Json>, String> {
        let name = args
            .first()
            .and_then(|arg| arg.as_str())
            .ok_or("extend-chunks requires a parameter name")?;
        let param = name.trim_start_matches(':').to_ascii_lowercase();
        if param.is_empty() {
            return Err("extend-chunks requires a parameter name".into());
        }
        if self.chunk_param_defs.contains_key(&param) {
            self.warn(&format!("Parameter {name} already defined for chunks."));
            return Ok(vec![Json::Null]);
        }
        let mut def = ChunkParamDef::default();
        if let Some(Json::Arr(options)) = args.get(1) {
            for option in options {
                let Json::Arr(pair) = option else { continue };
                let Some(key) = pair.first().and_then(|value| value.as_str()) else {
                    continue;
                };
                let value = pair.get(1).cloned().unwrap_or(Json::Null);
                match key.to_ascii_lowercase().as_str() {
                    "default-value" => def.default_value = value,
                    "merge-value-function" => {
                        def.merge_value = value.as_str().map(|value| {
                            value
                                .trim()
                                .trim_matches('\'')
                                .trim_matches('"')
                                .to_ascii_lowercase()
                        });
                    }
                    other => self.warn(&format!("extend-chunks option {other} is not supported.")),
                }
            }
        }
        self.chunk_param_defs.insert(param.clone(), def);
        let getter = format!("chunk-{param}");
        let setter = format!("set-chunk-{param}");
        self.commands.insert(
            getter.clone(),
            Command::builtin("Return a chunk parameter. Params: chunk-name."),
        );
        self.commands.insert(
            setter.clone(),
            Command::builtin("Set a chunk parameter. Params: chunk-name value."),
        );
        self.chunk_param_commands
            .insert(getter, (param.clone(), false));
        self.chunk_param_commands
            .insert(setter, (param.clone(), true));
        Ok(vec![Json::Str(format!("CHUNK-{}", param.to_uppercase()))])
    }

    fn chunk_param_command(
        &mut self,
        param: &str,
        set: bool,
        args: &[Json],
    ) -> Result<Vec<Json>, String> {
        let chunk = args
            .first()
            .and_then(|arg| arg.as_str())
            .ok_or("chunk parameter command requires a chunk name")?;
        let Some(canonical) = self
            .engine
            .as_ref()
            .and_then(|engine| engine.canonical_chunk_name_rpc(chunk))
        else {
            self.warn(&format!("Chunk {chunk} does not exist."));
            return Ok(vec![Json::Null]);
        };
        if set {
            let value = args.get(1).cloned().unwrap_or(Json::Null);
            if let Some(key) = self.chunk_meta_key(&canonical) {
                self.chunk_meta
                    .entry(key)
                    .or_default()
                    .params
                    .insert(param.to_string(), value.clone());
            }
            Ok(vec![value])
        } else {
            Ok(vec![self
                .chunk_param_value(&canonical, param)
                .unwrap_or(Json::Null)])
        }
    }

    fn find_matching_chunks_cmd(&mut self, args: &[Json]) -> Result<Vec<Json>, String> {
        let Some(spec) = args
            .first()
            .and_then(|arg| arg.as_f64())
            .map(|id| self.chunk_specs.borrow().get(id as i64))
            .flatten()
        else {
            self.warn("find-matching-chunks needs a valid chunk-spec id.");
            return Ok(vec![Json::Null]);
        };
        let chunks: Option<Vec<String>> = match args.get(1) {
            Some(Json::Arr(items)) => Some(
                items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_string))
                    .collect(),
            ),
            Some(Json::Str(name)) if name.eq_ignore_ascii_case("all") => None,
            Some(Json::Null) | None => None,
            _ => {
                self.warn("find-matching-chunks chunks parameter must be a list.");
                return Ok(vec![Json::Null]);
            }
        };
        let Some(engine) = self.engine.as_ref() else {
            self.warn("Find-matching-chunks called with no current model.");
            return Ok(vec![Json::Null]);
        };
        let found = engine.find_matching_chunks_rpc(&spec, chunks.as_deref());
        Ok(vec![Json::Arr(found.into_iter().map(Json::Str).collect())])
    }

    /// Invoke a registered command by name and return its first value. Remote
    /// commands are called directly on the owning connection so a command
    /// handler can use another client callback (for example a chunk count
    /// merge function) without trying to re-borrow the dispatcher.
    fn call_command_value(
        &mut self,
        name: &str,
        model: Option<&str>,
        args: Vec<Json>,
        remote: &mut dyn Remote,
    ) -> Result<Json, String> {
        if !self.has_command(name) {
            return Err(format!("Command {name:?} not found."));
        }
        let values = if self.command_is_remote(name) {
            let owner = self.command_connection(name);
            let local = self.remote_local_name(name).to_string();
            remote.call_from(owner.as_deref(), &local, model, args)?
        } else {
            self.evaluate(name, model, &args, remote)?
        };
        Ok(values.into_iter().next().unwrap_or(Json::Null))
    }

    fn merge_chunks_cmd(
        &mut self,
        args: &[Json],
        remote: &mut dyn Remote,
    ) -> Result<Vec<Json>, String> {
        let a = args
            .first()
            .and_then(|arg| arg.as_str())
            .ok_or("merge-chunks requires a chunk name")?;
        let b = args
            .get(1)
            .and_then(|arg| arg.as_str())
            .ok_or("merge-chunks requires a second chunk name")?;
        let Some(engine) = self.engine.as_ref() else {
            self.warn("Merge-chunks called with no current model.");
            return Ok(vec![Json::Null]);
        };
        let (Some(canonical_a), Some(canonical_b)) = (
            engine.canonical_chunk_name_rpc(a),
            engine.canonical_chunk_name_rpc(b),
        ) else {
            self.warn("merge-chunks requires two existing chunks.");
            return Ok(vec![Json::Null]);
        };
        if !engine
            .chunks_equal_rpc(&canonical_a, &canonical_b)
            .unwrap_or(false)
        {
            return Ok(vec![Json::Null]);
        }
        if canonical_a == canonical_b {
            return Ok(vec![Json::Str(a.to_uppercase())]);
        }
        let model = self.current_model.clone();
        let merges: Vec<(String, String)> = self
            .chunk_param_defs
            .iter()
            .filter_map(|(param, def)| {
                def.merge_value
                    .as_ref()
                    .map(|callback| (param.clone(), callback.clone()))
            })
            .collect();
        for (param, callback) in merges {
            let left = self
                .chunk_param_value(&canonical_a, &param)
                .unwrap_or(Json::Null);
            let right = self
                .chunk_param_value(&canonical_b, &param)
                .unwrap_or(Json::Null);
            match self.call_command_value(&callback, model.as_deref(), vec![left, right], remote) {
                Ok(value) => {
                    if let Some(key) = self.chunk_meta_key(&canonical_a) {
                        self.chunk_meta
                            .entry(key)
                            .or_default()
                            .params
                            .insert(param, value);
                    }
                }
                Err(error) => self.warn(&format!(
                    "Error while merging chunk parameter {param}: {error}"
                )),
            }
        }
        let immutable = self
            .chunk_meta(&canonical_a)
            .map(|meta| meta.immutable)
            .unwrap_or(false)
            || self
                .chunk_meta(&canonical_b)
                .map(|meta| meta.immutable)
                .unwrap_or(false);
        let merged = self
            .engine
            .as_mut()
            .map(|engine| engine.merge_chunks_rpc(&canonical_a, &canonical_b))
            .unwrap_or(false);
        if merged {
            if let Some(key) = self.chunk_meta_key(&canonical_a) {
                self.chunk_meta.entry(key).or_default().immutable |= immutable;
            }
            Ok(vec![Json::Str(a.to_uppercase())])
        } else {
            Ok(vec![Json::Null])
        }
    }

    /// Overridden model-body commands.
    fn load_dispatch_policy(&self) -> LoadDispatchPolicy {
        LoadDispatchPolicy {
            add_dm: self.command_is_remote("add-dm"),
            define_chunks: self.command_is_remote("define-chunks"),
            merge_chunks: self.command_is_remote("merge-chunks"),
            goal_focus: self.command_is_remote("goal-focus") || self.goal_buffer_owned(),
        }
    }

    /// Remove the static state for model-body forms that the remote command
    /// will own, so the built-in path does not apply them a second time.
    fn apply_load_dispatch_clearing(&self, def: &mut Model) {
        let policy = self.load_dispatch_policy();
        if policy.add_dm {
            def.chunks.clear();
        }
        if policy.define_chunks {
            def.defined_chunks.clear();
        }
        if policy.merge_chunks {
            def.merge_chunks.clear();
        }
        if policy.goal_focus {
            def.initial_goal = None;
            def.goal_focuses.clear();
        }
    }

    fn load_actions_for(&self, model: &str) -> Vec<(String, Vec<Json>)> {
        let actions = self
            .defs
            .iter()
            .find(|def| def.name.eq_ignore_ascii_case(model))
            .map(|def| def.load_actions.clone())
            .unwrap_or_default();
        let policy = self.load_dispatch_policy();
        actions
            .into_iter()
            .filter(|action| policy.enabled(&action.command))
            .map(|action| {
                (
                    action.command.to_ascii_lowercase(),
                    action.args.iter().map(sexp_to_json).collect(),
                )
            })
            .collect()
    }

    /// The Python replacement goal module's `goal-focus` only accepts a chunk
    /// name. Define a chunk for a spec-list argument and return its name.
    pub fn normalize_goal_focus_args(&mut self, args: &[Json]) -> Result<Vec<Json>, String> {
        if !matches!(args.first(), Some(Json::Arr(_))) {
            return Ok(args.to_vec());
        }
        let before = self
            .current_def_mut()
            .map(|def| def.defined_chunks.len())
            .unwrap_or(0);
        let mut null = NullRemote;
        self.invoke("define-chunks", &args[..1], &mut null)?;
        if let Some(chunk) = self
            .current_def_mut()
            .and_then(|def| def.defined_chunks.get(before))
        {
            Ok(vec![Json::Str(chunk.name.clone())])
        } else {
            Ok(args.to_vec())
        }
    }

    /// The Python replacement goal module's `goal-focus` only accepts a chunk
    /// name. Define chunks for model-body spec lists and forward their names.
    fn normalize_goal_focus_actions(
        &mut self,
        _model: &str,
        mut actions: Vec<(String, Vec<Json>)>,
    ) -> Result<Vec<(String, Vec<Json>)>, String> {
        if !self.command_is_remote("goal-focus") {
            return Ok(actions);
        }
        for (command, args) in &mut actions {
            if command != "goal-focus" || !matches!(args.first(), Some(Json::Arr(_))) {
                continue;
            }
            let before = self
                .current_def_mut()
                .map(|def| def.defined_chunks.len())
                .unwrap_or(0);
            let mut null = NullRemote;
            self.invoke("define-chunks", &args[..1], &mut null)?;
            if let Some(chunk) = self
                .current_def_mut()
                .and_then(|def| def.defined_chunks.get(before))
            {
                *args = vec![Json::Str(chunk.name.clone())];
            }
        }
        Ok(actions)
    }

    /// Dispatch the model's load actions that are owned by a remote command.
    fn dispatch_load_actions(
        &mut self,
        model: &str,
        remote: &mut dyn Remote,
    ) -> Result<(), String> {
        for (command, args) in self.load_actions_for(model) {
            self.evaluate(&command, Some(model), &args, remote)?;
        }
        Ok(())
    }

    fn finish_deferred_tertiary(&mut self, model: &str) -> Result<(), String> {
        if let Some(eng) = self.engine_mut_for(model) {
            eng.run_deferred_tertiary_reset()
                .map_err(|e| e.to_string())?;
            eng.set_defer_tertiary_reset(false);
        }
        Ok(())
    }

    /// Actions queued for the server to dispatch after the load call returns.
    pub fn take_pending_load_dispatches(&mut self) -> Vec<PendingLoadDispatch> {
        std::mem::take(&mut self.pending_load_dispatches)
    }

    /// Finish the tertiary reset after a deferred load action completes.
    pub fn finish_pending_load(&mut self, model: &str) -> Result<(), String> {
        self.finish_deferred_tertiary(model)
    }

    /// Drop a model whose deferred load action failed.
    pub fn abort_pending_load(&mut self, model: &str, previous: Option<&str>) {
        self.remove_model(model);
        if let Some(previous) = previous {
            let _ = self.activate_model(previous);
        }
    }

    /// Add one model definition and make it the current model. Existing models
    /// are retained, which is the multi-model load behavior.
    fn add_model_definition(
        &mut self,
        mut def: Model,
        source: Option<String>,
        remote: &mut dyn Remote,
        allow_load_dispatch: bool,
    ) -> Result<(), String> {
        let name = def.name.clone();
        self.chunk_specs.borrow_mut().clear();
        if self
            .model_order
            .iter()
            .any(|n| n.eq_ignore_ascii_case(&name))
        {
            self.remove_model(&name);
        }

        // Keep only the trace that has not been delivered yet. Rebuilding from
        // each engine's `out_since(0)` would replay a previous run into a
        // client's load monitor (the Environment's "SUCCESSFUL Load" popup).
        let was_multi = self.model_order.len() > 1;
        let pending_multi = was_multi.then(|| {
            let pos = self.global_trace_pos.min(self.global_trace.len());
            (
                self.global_trace[pos..].to_vec(),
                self.global_trace_kinds[pos.min(self.global_trace_kinds.len())..].to_vec(),
                self.global_trace_levels[pos.min(self.global_trace_levels.len())..].to_vec(),
            )
        });
        let pending_single = (!was_multi && self.model_order.len() == 1).then(|| {
            let old_name = self.current_model.clone().unwrap_or_default();
            let pos = self.trace_pos;
            let eng = self.engine.as_ref().expect("model_order has an engine");
            (
                old_name,
                eng.out_since(pos),
                eng.out_kinds_since(pos),
                eng.out_levels_since(pos),
            )
        });

        let previous_current = self.current_model.clone();
        let policy = if allow_load_dispatch {
            self.load_dispatch_policy()
        } else {
            def.load_actions.clear();
            LoadDispatchPolicy::default()
        };
        let defer_tertiary = policy.any();
        self.apply_load_dispatch_clearing(&mut def);
        let mut eng = self.make_engine(&def, defer_tertiary)?;
        self.install_stepper_hook(&name, &mut eng);
        self.defs.push(def);
        self.def_sources.push(source);
        self.model_order.push(name.clone());
        if let Some(old) = self.engine.take() {
            if let Some(old_name) = self.current_model.take() {
                self.inactive.push(NamedEngine {
                    name: old_name,
                    engine: old,
                });
            }
        }
        self.engine = Some(eng);
        self.current_model = Some(name.clone());
        self.sync_multi_model_flags();
        if defer_tertiary && remote.defer_load_dispatch() {
            let actions = self.load_actions_for(&name);
            let actions = self.normalize_goal_focus_actions(&name, actions)?;
            if actions.is_empty() {
                self.finish_deferred_tertiary(&name)?;
            } else {
                self.pending_load_dispatches.push(PendingLoadDispatch {
                    model: name.clone(),
                    actions,
                    previous_current: previous_current.clone(),
                });
            }
        } else if defer_tertiary {
            let dispatched = self
                .dispatch_load_actions(&name, remote)
                .and_then(|()| self.finish_deferred_tertiary(&name));
            if let Err(error) = dispatched {
                self.remove_model(&name);
                if let Some(previous) = previous_current {
                    let _ = self.activate_model(&previous);
                }
                return Err(error);
            }
        }
        self.seed_global_trace_after_add(&name, pending_multi, pending_single);
        Ok(())
    }

    /// Seed the global trace after adding `name`, retaining only lines that
    /// were not delivered before the add. Older engines' delivered prefixes are
    /// never re-read; the new engine's output is delivered from index 0.
    fn seed_global_trace_after_add(
        &mut self,
        name: &str,
        pending_multi: Option<(Vec<String>, Vec<TraceKind>, Vec<Out>)>,
        pending_single: Option<(String, Vec<String>, Vec<TraceKind>, Vec<Out>)>,
    ) {
        if self.model_order.len() <= 1 {
            self.global_trace.clear();
            self.global_trace_kinds.clear();
            self.global_trace_levels.clear();
            self.global_trace_pos = 0;
            // The engine is fresh, so none of its output has been delivered.
            self.trace_pos = 0;
            return;
        }
        let model_width =
            crate::engine::multi::model_column_width(self.model_order.iter().map(String::len));
        let mut lines = Vec::new();
        let mut kinds = Vec::new();
        let mut levels = Vec::new();
        if let Some((l, k, v)) = pending_multi {
            lines.extend(l);
            kinds.extend(k);
            levels.extend(v);
        }
        if let Some((old_name, l, k, v)) = pending_single {
            for (i, line) in l.into_iter().enumerate() {
                lines.push(crate::engine::multi::with_model_column(
                    &line,
                    &old_name,
                    model_width,
                ));
                kinds.push(k.get(i).copied().unwrap_or(TraceKind::Model));
                levels.push(v.get(i).copied().unwrap_or(Out::Low));
            }
        }
        if let Some(eng) = &self.engine {
            let new_lines = eng.out_since(0);
            let new_kinds = eng.out_kinds_since(0);
            let new_levels = eng.out_levels_since(0);
            for (i, line) in new_lines.into_iter().enumerate() {
                lines.push(crate::engine::multi::with_model_column(
                    &line,
                    name,
                    model_width,
                ));
                kinds.push(new_kinds.get(i).copied().unwrap_or(TraceKind::Model));
                levels.push(new_levels.get(i).copied().unwrap_or(Out::Low));
            }
        }
        self.global_trace = lines;
        self.global_trace_kinds = kinds;
        self.global_trace_levels = levels;
        self.global_trace_pos = 0;
    }

    fn activate_model(&mut self, name: &str) -> Result<(), String> {
        if self.current_model.as_deref() == Some(name) {
            return Ok(());
        }
        let Some(pos) = self
            .inactive
            .iter()
            .position(|m| m.name.eq_ignore_ascii_case(name))
        else {
            return Err(format!(
                "Model {name:?} is not loaded; multiple models are supported, but this name is unknown."
            ));
        };
        let target = self.inactive.remove(pos);
        let old = self.engine.take();
        let old_name = self.current_model.take();
        if let (Some(old), Some(old_name)) = (old, old_name) {
            self.inactive.push(NamedEngine {
                name: old_name,
                engine: old,
            });
        }
        self.current_model = Some(target.name);
        self.engine = Some(target.engine);
        Ok(())
    }

    fn rebuild_global_trace(&mut self) {
        self.global_trace.clear();
        self.global_trace_kinds.clear();
        self.global_trace_levels.clear();
        if self.model_order.len() <= 1 {
            self.global_trace_pos = 0;
            return;
        }
        let model_width =
            crate::engine::multi::model_column_width(self.model_order.iter().map(String::len));
        for name in &self.model_order {
            if let Some(eng) = self.engine_for(name) {
                let lines = eng.out_since(0);
                let kinds = eng.out_kinds_since(0);
                let levels = eng.out_levels_since(0);
                for (i, line) in lines.into_iter().enumerate() {
                    self.global_trace
                        .push(crate::engine::multi::with_model_column(
                            &line,
                            name,
                            model_width,
                        ));
                    self.global_trace_kinds
                        .push(kinds.get(i).copied().unwrap_or(TraceKind::Model));
                    self.global_trace_levels
                        .push(levels.get(i).copied().unwrap_or(Out::Low));
                }
            }
        }
        self.global_trace_pos = 0;
    }

    /// Append only the lines each model emitted after `marks` to the global
    /// multi-model trace, preserving the already-consumed prefix.
    fn append_multi_trace_since(&mut self, marks: &[(String, usize)]) {
        let model_width =
            crate::engine::multi::model_column_width(self.model_order.iter().map(String::len));
        let mut rows = Vec::new();
        for (name, mark) in marks {
            let Some(eng) = self.engine_for(name) else {
                continue;
            };
            let lines = eng.out_since(*mark);
            let kinds = eng.out_kinds_since(*mark);
            let levels = eng.out_levels_since(*mark);
            for (i, line) in lines.into_iter().enumerate() {
                rows.push((
                    crate::engine::multi::with_model_column(&line, name, model_width),
                    kinds.get(i).copied().unwrap_or(TraceKind::Model),
                    levels.get(i).copied().unwrap_or(Out::Low),
                ));
            }
        }
        for (line, kind, level) in rows {
            self.global_trace.push(line);
            self.global_trace_kinds.push(kind);
            self.global_trace_levels.push(level);
        }
    }

    fn remove_model(&mut self, name: &str) {
        if let Some(idx) = self
            .defs
            .iter()
            .position(|d| d.name.eq_ignore_ascii_case(name))
        {
            self.defs.remove(idx);
            if idx < self.def_sources.len() {
                self.def_sources.remove(idx);
            }
        }
        self.model_order.retain(|n| !n.eq_ignore_ascii_case(name));
        if self
            .current_model
            .as_deref()
            .is_some_and(|n| n.eq_ignore_ascii_case(name))
        {
            self.engine = None;
            self.current_model = None;
        }
        self.inactive.retain(|m| !m.name.eq_ignore_ascii_case(name));
        self.clear_chunk_meta_for_model(name);
        self.speech_models
            .retain(|model| !model.eq_ignore_ascii_case(name));
        self.windows
            .retain(|window_model, _| !window_model.eq_ignore_ascii_case(name));
        self.sync_multi_model_flags();
        if self.model_order.is_empty() {
            self.prune_stale_module_factories();
        }
    }

    /// The command registry (for `check`/`list-commands`/`add`/`remove`).
    pub fn commands(&self) -> &BTreeMap<String, Command> {
        &self.commands
    }

    /// Register a client-owned command.
    ///
    /// This is the low-level registration used by the loader and tests. The RPC
    /// policy (built-in replacement, model-state checks) lives in
    /// [`Session::add_remote_checked`].
    pub fn add_remote(
        &mut self,
        name: &str,
        local_name: Option<String>,
        connection: Option<String>,
    ) {
        let c = Command {
            owner: Owner::Remote { local_name },
            before: Vec::new(),
            after: Vec::new(),
            simple: Vec::new(),
            doc: String::new(),
            connection,
        };
        self.commands.insert(name.to_string(), c);
    }

    /// Whether any model is currently loaded.
    fn models_loaded(&self) -> bool {
        !self.defs.is_empty() || self.engine.is_some() || !self.model_order.is_empty()
    }

    /// Detach `name` from every command's before/after/simple monitor lists.
    fn detach_monitor(&mut self, name: &str) {
        for command in self.commands.values_mut() {
            for list in [&mut command.before, &mut command.after, &mut command.simple] {
                list.retain(|monitor| monitor != name);
            }
        }
    }

    /// Put a stashed built-in back once its remote replacement is gone.
    fn restore_builtin(&mut self, name: &str) {
        if self.commands.contains_key(name) {
            return;
        }
        if let Some(command) = self.removed_builtins.remove(name) {
            self.commands.insert(name.to_string(), command);
        }
    }

    /// Register a client-owned command under the dispatcher's add rules.
    ///
    /// A built-in can only be replaced after it has been removed, and only while
    /// no model is loaded (`RPC-MODULES-WORK.md` §5.5).
    pub fn add_remote_checked(
        &mut self,
        name: &str,
        local_name: Option<String>,
        connection: Option<String>,
    ) -> Result<(), String> {
        if is_overridable_builtin(name) && self.models_loaded() {
            return Err(format!(
                "Cannot replace built-in command {name:?} when a model is loaded; call clear-all first."
            ));
        }
        if let Some(owner) = self.commands.get(name).map(|c| c.owner.clone()) {
            if owner == Owner::Builtin {
                if !is_overridable_builtin(name) {
                    return Err(format!(
                        "Command {name:?} is a built-in and cannot be replaced."
                    ));
                }
                if self.models_loaded() {
                    return Err(format!(
                        "Cannot replace built-in command {name:?} when a model is loaded; call clear-all first."
                    ));
                }
                return Err(format!(
                    "Command {name:?} is a built-in; remove it before adding a replacement."
                ));
            }
        }
        self.add_remote(name, local_name, connection);
        Ok(())
    }

    pub fn set_command_doc(&mut self, name: &str, doc: &str) {
        if let Some(c) = self.commands.get_mut(name) {
            c.doc = doc.to_string();
        }
    }

    /// The documentation string for a registered command (`check` result 2).
    pub fn command_doc(&self, name: &str) -> Option<String> {
        self.commands.get(name).map(|c| c.doc.clone())
    }

    /// Remove a command and restore the built-in it replaced.
    ///
    /// Allowlisted built-ins may only be removed while no model is loaded; the
    /// same restriction applies to the remote command that replaced one.
    pub fn remove_checked(&mut self, name: &str) -> Result<(), String> {
        let Some(is_builtin) = self.commands.get(name).map(|c| c.owner == Owner::Builtin) else {
            return Err(format!(
                "Command {name:?} not in the table and cannot be removed."
            ));
        };
        if is_builtin {
            if !is_overridable_builtin(name) {
                return Err(format!(
                    "Built-in command {name:?} cannot be removed or replaced."
                ));
            }
            if self.models_loaded() {
                return Err(format!(
                    "Cannot remove built-in command {name:?} when a model is loaded; call clear-all first."
                ));
            }
            let mut command = self.commands.remove(name).expect("checked command exists");
            command.before.clear();
            command.after.clear();
            command.simple.clear();
            self.detach_monitor(name);
            self.removed_builtins.insert(name.to_string(), command);
        } else {
            let shadows_builtin = self.removed_builtins.contains_key(name);
            if shadows_builtin && self.models_loaded() {
                return Err(format!(
                    "Cannot remove replacement for built-in command {name:?} when a model is loaded; call clear-all first."
                ));
            }
            self.commands.remove(name);
            self.detach_monitor(name);
            if shadows_builtin {
                self.restore_builtin(name);
            }
        }
        Ok(())
    }

    /// Remove a command. Returns `false` for missing or protected commands; use
    /// [`Session::remove_checked`] for the reason.
    pub fn remove(&mut self, name: &str) -> bool {
        self.remove_checked(name).is_ok()
    }

    /// Remove every command and monitor registration owned by a connection.
    ///
    /// The dispatcher does this when an external client disconnects
    /// (`framework/dispatcher.lisp:1500`). A command that shadowed an
    /// allowlisted built-in restores it.
    pub fn remove_connection(&mut self, connection: &str) {
        let owned: Vec<String> = self
            .commands
            .iter()
            .filter(|(_, c)| c.connection.as_deref() == Some(connection))
            .map(|(name, _)| name.clone())
            .collect();
        for name in &owned {
            self.commands.remove(name);
        }
        for name in &owned {
            self.detach_monitor(name);
        }
        for name in &owned {
            self.restore_builtin(name);
        }
        if self.models_loaded() {
            if self
                .module_factories
                .iter()
                .any(|factory| factory.connection().as_deref() == Some(connection))
            {
                self.stale_module_connections.insert(connection.to_string());
            }
        } else {
            self.module_factories
                .retain(|factory| factory.connection().as_deref() != Some(connection));
        }
    }

    /// Attach a monitor (`monitor`, `framework/dispatcher.lisp:1152`).
    pub fn add_monitor(&mut self, command: &str, monitor: &str, when: MonitorWhen) {
        if let Some(c) = self.commands.get_mut(command) {
            let list = match when {
                MonitorWhen::Before => &mut c.before,
                MonitorWhen::After => &mut c.after,
                MonitorWhen::Simple => &mut c.simple,
            };
            if !list.iter().any(|m| m == monitor) {
                list.push(monitor.to_string());
            }
        }
    }

    /// Detach a monitor (`remove-monitor`).
    pub fn remove_monitor(&mut self, command: &str, monitor: &str) {
        if let Some(c) = self.commands.get_mut(command) {
            for list in [&mut c.before, &mut c.after, &mut c.simple] {
                list.retain(|m| m != monitor);
            }
        }
    }

    /// Whether a command exists (`check`).
    pub fn has_command(&self, name: &str) -> bool {
        self.commands.contains_key(name)
    }

    fn command_entry(&self, name: &str) -> Option<&Command> {
        self.commands.get(name).or_else(|| {
            self.commands
                .iter()
                .find(|(command, _)| command.eq_ignore_ascii_case(name))
                .map(|(_, command)| command)
        })
    }

    /// Whether `name` is owned by a remote client. Used to dispatch a queued
    /// window action as a callback instead of invoking it server-side.
    pub fn command_is_remote(&self, name: &str) -> bool {
        self.command_entry(name)
            .map(|c| matches!(c.owner, Owner::Remote { .. }))
            .unwrap_or(false)
    }

    /// The registered spelling of a command, for case-insensitive dispatches
    /// such as engine-fired task commands.
    pub fn command_connection(&self, name: &str) -> Option<String> {
        self.command_entry(name)
            .and_then(|command| command.connection.clone())
    }

    /// The client procedure to call for a remote command.  A Tcl client
    /// registers `load_monitor_3` but wants its callback to execute the
    /// underlying proc `record_load_traces`; `add` stores that as the
    /// command's local name.  Direct callback paths (monitors, stepper,
    /// device actions) must go through this mapping too, not just
    /// `Session::evaluate`.
    pub fn remote_local_name<'a>(&'a self, name: &'a str) -> &'a str {
        let Some((registered, command)) = self.commands.get_key_value(name).or_else(|| {
            self.commands
                .iter()
                .find(|(command, _)| command.eq_ignore_ascii_case(name))
        }) else {
            return name;
        };
        match &command.owner {
            Owner::Remote {
                local_name: Some(local),
            } => local.as_str(),
            // Engine-fired task commands are uppercase; the client registered
            // the original spelling (usually lowercase).
            _ => registered.as_str(),
        }
    }

    /// The simple monitors of a command, each with whether it is
    /// client-owned (`call_remote_reentrant`) or server-side
    /// (`Session::evaluate`). A model-fired command's monitors must run with
    /// the session borrow released when they are client-owned, since their
    /// handler may call back in (`paired-learning`'s `respond-to-key-press`
    /// calls `get-time`).
    pub fn simple_monitors(&self, name: &str) -> Vec<(String, bool)> {
        self.commands
            .get(name)
            .map(|c| {
                c.simple
                    .iter()
                    .map(|m| {
                        let remote = self
                            .commands
                            .get(m)
                            .map(|mc| matches!(mc.owner, Owner::Remote { .. }))
                            .unwrap_or(false);
                        (m.clone(), remote)
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Take the commands the model fired during the last run, as
    /// `(name, model, key)` (see `Engine::take_fired_commands`). The server
    /// dispatches them to their monitors so a client's `monitor-command`
    /// handler runs, as ACT-R's `output-key` does mid-run.
    pub fn take_fired_commands(&mut self) -> Vec<(String, String, String)> {
        let mut out = self
            .engine
            .as_mut()
            .map(|e| e.take_fired_commands())
            .unwrap_or_default();
        for model in &mut self.inactive {
            out.extend(model.engine.take_fired_commands());
        }
        out
    }

    /// Task commands fired by `!eval!` since the last call, with their
    /// evaluated arguments rendered as Lisp text.
    pub fn take_fired_task_commands(&mut self) -> Vec<(String, Vec<String>)> {
        let mut out = self
            .engine
            .as_mut()
            .map(|e| e.take_fired_task_commands())
            .unwrap_or_default();
        for model in &mut self.inactive {
            out.extend(model.engine.take_fired_task_commands());
        }
        out
    }

    /// A pending embedder `imaginal-action` request, with its command,
    /// rendered arguments, and whether it is a simple action.
    pub fn take_pending_host_action(&mut self) -> Option<(String, Vec<String>, bool)> {
        self.engine
            .as_mut()
            .and_then(|e| e.take_pending_host_action())
    }

    /// Complete a pending embedder `imaginal-action`.
    pub fn complete_host_action(
        &mut self,
        result: Option<&str>,
        simple: bool,
    ) -> Result<(), String> {
        self.engine
            .as_mut()
            .ok_or_else(|| "no model loaded".to_string())?
            .complete_host_action(result, simple)
            .map_err(|e| e.to_string())
    }

    /// Take the trace lines and their streams since the last call.
    pub fn take_trace_events(&mut self) -> Vec<(String, TraceKind)> {
        let fallback_model = self.current_model.clone().unwrap_or_default();
        let collected: Vec<(String, TraceKind, Out, String)> = if self.model_order.len() > 1 {
            let pos = self.global_trace_pos;
            let lines = self.global_trace[pos.min(self.global_trace.len())..].to_vec();
            let kinds = self.global_trace_kinds[pos.min(self.global_trace_kinds.len())..].to_vec();
            let levels =
                self.global_trace_levels[pos.min(self.global_trace_levels.len())..].to_vec();
            self.global_trace_pos = self.global_trace.len();
            lines
                .into_iter()
                .enumerate()
                .map(|(i, line)| {
                    let model =
                        trace_model_from_line(&line).unwrap_or_else(|| fallback_model.clone());
                    (
                        line,
                        kinds.get(i).copied().unwrap_or(TraceKind::Model),
                        levels.get(i).copied().unwrap_or(Out::Low),
                        model,
                    )
                })
                .collect()
        } else if let Some(eng) = &self.engine {
            let pos = self.trace_pos;
            let lines = eng.out_since(pos);
            let kinds = eng.out_kinds_since(pos);
            let levels = eng.out_levels_since(pos);
            self.trace_pos = eng.out_len();
            lines
                .into_iter()
                .enumerate()
                .map(|(i, line)| {
                    (
                        line,
                        kinds.get(i).copied().unwrap_or(TraceKind::Model),
                        levels.get(i).copied().unwrap_or(Out::Low),
                        fallback_model.clone(),
                    )
                })
                .collect()
        } else {
            Vec::new()
        };
        // `record-history "trace-history"` captures the complete stream.
        if self.hist_recording.contains("TRACE-HISTORY") {
            self.hist_trace
                .extend(
                    collected
                        .iter()
                        .map(|(line, _, level, model)| TraceHistoryRecord {
                            line: line.clone(),
                            level: *level,
                            model: model.clone(),
                        }),
                );
        }
        collected
            .into_iter()
            .map(|(line, kind, _, _)| (line, kind))
            .collect()
    }

    /// Take just the trace text since the last call.
    pub fn take_trace(&mut self) -> Vec<String> {
        self.take_trace_events()
            .into_iter()
            .map(|(line, _)| line)
            .collect()
    }

    /// The record JSON strings for a history stream, or `None` if the stream
    /// is not supported.
    fn history_records(&self, name: &str) -> Option<Vec<String>> {
        match name {
            "TRACE-HISTORY" => Some(self.hist_trace.iter().map(trace_record).collect()),
            "RETRIEVAL-HISTORY" => Some(
                self.engine
                    .as_ref()
                    .map(|e| e.retrieval_history().iter().map(retrieval_record).collect())
                    .unwrap_or_default(),
            ),
            "BUFFER-HISTORY" => Some(
                self.engine
                    .as_ref()
                    .map(|e| {
                        e.buffer_history()
                            .into_iter()
                            .map(|(t, rows)| buffer_history_record(t, &rows))
                            .collect()
                    })
                    .unwrap_or_default(),
            ),
            "VISICON-HISTORY" => Some(
                self.engine
                    .as_ref()
                    .map(|e| {
                        e.visicon_history()
                            .iter()
                            .map(|(t, items)| visicon_history_record(*t, items))
                            .collect()
                    })
                    .unwrap_or_default(),
            ),
            "AUDICON-HISTORY" => Some(
                self.engine
                    .as_ref()
                    .map(|e| {
                        e.audicon_history()
                            .iter()
                            .map(|(t, items)| visicon_history_record(*t, items))
                            .collect()
                    })
                    .unwrap_or_default(),
            ),
            "BUFFER-TRACE" => Some(
                self.engine
                    .as_ref()
                    .map(|e| {
                        e.buffer_trace()
                            .into_iter()
                            .map(|(t, rows)| buffer_trace_record(t, &rows))
                            .collect()
                    })
                    .unwrap_or_default(),
            ),
            // Graphic traces are processors over `buffer-trace`.
            "HORIZONTAL-GRAPHIC-TRACE" | "VERTICAL-GRAPHIC-TRACE" => {
                let vertical = name == "VERTICAL-GRAPHIC-TRACE";
                self.engine.as_ref().map(|e| {
                    let now_ms = (e.time_secs() * 1000.0).round() as i64;
                    graphic_trace_items(&e.buffer_trace(), vertical, now_ms)
                })
            }
            "BLENDING-TRACE" => Some(blending_trace_records(
                self.engine
                    .as_ref()
                    .map(|e| e.blending_history())
                    .unwrap_or(&[]),
            )),
            "BLENDING-ENVIRONMENT-HISTORY" => {
                self.engine.as_ref().map(blending_environment_records)
            }
            "PRODUCTION-HISTORY" => self.engine.as_ref().map(production_history_records),
            // `production-grid` is a processor over `production-history`.
            "PRODUCTION-GRID" => self.engine.as_ref().map(production_grid_records),
            "PRODUCTION-GRAPH-ALL"
            | "PRODUCTION-GRAPH-FREQ"
            | "PRODUCTION-GRAPH-CYCLES"
            | "PRODUCTION-GRAPH-U-CYCLES"
            | "PRODUCTION-GRAPH-RUNS"
            | "PRODUCTION-GRAPH-U-RUNS"
            | "PRODUCTION-GRAPH-UTILITY" => {
                let mode = match name {
                    "PRODUCTION-GRAPH-FREQ" => ProductionGraphMode::Frequencies,
                    "PRODUCTION-GRAPH-CYCLES" => ProductionGraphMode::Cycles,
                    "PRODUCTION-GRAPH-U-CYCLES" => ProductionGraphMode::UniqueCycles,
                    "PRODUCTION-GRAPH-RUNS" => ProductionGraphMode::Runs,
                    "PRODUCTION-GRAPH-U-RUNS" => ProductionGraphMode::UniqueRuns,
                    "PRODUCTION-GRAPH-UTILITY" => ProductionGraphMode::Utilities,
                    _ => ProductionGraphMode::All,
                };
                self.engine
                    .as_ref()
                    .map(|e| production_graph_history_records(e, mode))
            }
            // BOLD predictions are processors over `buffer-trace`.
            "BOLD-PREDICTION-WITH-TIME" | "BOLD-PREDICTION-WITH-TIME-SCALED" => {
                let scaled = name == "BOLD-PREDICTION-WITH-TIME-SCALED";
                self.engine
                    .as_ref()
                    .map(|e| e.bold_prediction_with_times(scaled))
                    .unwrap_or_default()
                    .into_iter()
                    .map(|j| j.write())
                    .collect::<Vec<_>>()
                    .into()
            }
            _ => None,
        }
    }

    /// The trace since the last call as an output string, in the same shape as
    /// [`Engine::output`] â€” the trailing newline is included so a final blank
    /// trace line survives `str::lines`. A command whose output ends with
    /// `command-output`'s newline (e.g. `pprint-chunks`) leaves that blank line.
    pub fn take_trace_output(&mut self) -> String {
        let lines = self.take_trace();
        if lines.is_empty() {
            return String::new();
        }
        let mut s = lines.join("\n");
        s.push('\n');
        s
    }

    pub fn current_model(&self) -> Option<&str> {
        self.current_model.as_deref()
    }

    /// Model names in load order (`mp-models`).
    pub fn models(&self) -> Vec<String> {
        self.model_order.clone()
    }

    /// The live engine, for a harness that drives non-command steps at the
    /// engine level while routing commands through [`Session::evaluate`].
    pub fn engine_mut(&mut self) -> Option<&mut Engine> {
        self.engine.as_mut()
    }

    /// Install (or clear) the session-wide embedder `:sim-hook`.  The hook is
    /// applied to the selected engine, every inactive engine, and any model
    /// loaded later.
    pub fn set_sim_hook(
        &mut self,
        hook: Option<Rc<dyn Fn(&HookValue, &HookValue) -> Option<f32>>>,
    ) {
        self.sim_hook = hook.clone();
        if let Some(eng) = &mut self.engine {
            eng.set_sim_hook(hook.clone());
        }
        for model in &mut self.inactive {
            model.engine.set_sim_hook(hook.clone());
        }
    }

    /// Install (or clear) the session-wide embedder `:ppm-hook`.
    pub fn set_ppm_hook(&mut self, hook: Option<PpmHookFn>) {
        self.ppm_hook = hook.clone();
        if let Some(eng) = &mut self.engine {
            eng.set_ppm_hook(hook.clone());
        }
        for model in &mut self.inactive {
            model.engine.set_ppm_hook(hook.clone());
        }
    }

    /// Whether more than one model is loaded.
    pub fn is_multi(&self) -> bool {
        self.model_order.len() > 1
    }

    /// Drive all loaded models on the shared meta-process clock.
    pub fn run_multi_secs(&mut self, secs: f64, _trace: bool, width: usize) -> Result<(), String> {
        if !self.is_multi() {
            return self
                .engine
                .as_mut()
                .ok_or_else(|| "no model loaded".to_string())?
                .run_secs(secs)
                .map_err(|e| e.to_string());
        }
        let mut trace_lines = std::mem::take(&mut self.global_trace);
        let mut kinds = std::mem::take(&mut self.global_trace_kinds);
        let mut levels = std::mem::take(&mut self.global_trace_levels);
        let mut time = self.global_time_ms;
        let events = {
            let mut refs: Vec<(&str, &mut Engine)> = Vec::new();
            if let (Some(name), Some(eng)) = (self.current_model.as_deref(), self.engine.as_mut()) {
                refs.push((name, eng));
            }
            for m in &mut self.inactive {
                refs.push((m.name.as_str(), &mut m.engine));
            }
            crate::engine::multi::run_models(
                &mut refs,
                secs,
                width,
                &mut time,
                &mut trace_lines,
                &mut kinds,
                &mut levels,
            )
            .map_err(|e| e.to_string())?
        };
        self.global_trace = trace_lines;
        self.global_trace_kinds = kinds;
        self.global_trace_levels = levels;
        self.global_time_ms = time;
        self.global_run_events += events;
        Ok(())
    }

    /// Install a scripted device and rebuild the engine around it (the spec
    /// harness's `<name>.device.sexp` sidecar).
    pub fn set_device(&mut self, device: DeviceSetup) -> Result<(), String> {
        self.device = device;
        self.build_engine()
    }

    pub fn set_current_model(&mut self, name: Option<String>) {
        if let Some(name) = name {
            let _ = self.activate_model(&name);
        } else {
            self.current_model = None;
        }
    }

    /// `evaluate <name> <args>`: run the underlying handler plus its
    /// before/after/simple monitors (`execute-command`,
    /// `framework/dispatcher.lisp:1076`).
    pub fn evaluate(
        &mut self,
        name: &str,
        model: Option<&str>,
        args: &[Json],
        remote: &mut dyn Remote,
    ) -> Result<Vec<Json>, String> {
        let model = normalize_model_name(model);
        let c = self.commands.get(name).cloned().ok_or_else(|| {
            format!("Command {name:?} not found in the table and cannot be executed.")
        })?;
        let original_model = self.current_model.clone();
        let switched = if let Some(target) = model {
            if self.current_model.as_deref() != Some(target) {
                self.activate_model(target)?;
                true
            } else {
                false
            }
        } else {
            false
        };
        for m in c.before.clone() {
            if let Err(e) = self.eval_command(&m, model, args, remote) {
                self.warn(&format!(
                    "Error while calling {m:?} as a before monitor for {name:?}: {e}"
                ));
            }
        }
        let result = self.underlying(&c, name, model, args, remote);
        let (success, values) = match &result {
            Ok(v) => (true, Some(v.clone())),
            Err(_) => (false, None),
        };
        for m in c.after.clone() {
            let mut a = vec![Json::Str(name.to_string()), Json::Arr(args.to_vec())];
            a.push(Json::Bool(success));
            a.push(values.clone().map(Json::Arr).unwrap_or(Json::Null));
            if let Err(e) = self.eval_command(&m, model, &a, remote) {
                self.warn(&format!(
                    "Error while calling {m:?} as an after monitor for {name:?}: {e}"
                ));
            }
        }
        for m in c.simple.clone() {
            if let Err(e) = self.eval_command(&m, model, args, remote) {
                self.warn(&format!(
                    "Error while calling {m:?} as a monitor for {name:?}: {e}"
                ));
            }
        }
        if switched && !name.eq_ignore_ascii_case("set-current-model") {
            if let Some(original) = original_model {
                let _ = self.activate_model(&original);
            }
        }
        result
    }

    /// Invoke a command's underlying function without its own monitors
    /// (`evaluate-command`).
    fn eval_command(
        &mut self,
        name: &str,
        model: Option<&str>,
        args: &[Json],
        remote: &mut dyn Remote,
    ) -> Result<Vec<Json>, String> {
        let c = self.commands.get(name).cloned().ok_or_else(|| {
            format!("Command {name:?} not found in the table and cannot be executed.")
        })?;
        self.underlying(&c, name, model, args, remote)
    }

    fn underlying(
        &mut self,
        c: &Command,
        name: &str,
        model: Option<&str>,
        args: &[Json],
        remote: &mut dyn Remote,
    ) -> Result<Vec<Json>, String> {
        match &c.owner {
            Owner::Builtin => {
                let previous = self.engine.as_ref().map(|e| e.output_kind());
                if let Some(eng) = &mut self.engine {
                    eng.set_output_kind(command_trace_kind(name));
                }
                let result = self.invoke(name, args, remote);
                if let (Some(eng), Some(previous)) = (&mut self.engine, previous) {
                    eng.set_output_kind(previous);
                }
                result
            }
            Owner::None => Ok(vec![Json::Bool(true)]),
            Owner::Remote { local_name } => {
                let call = local_name.clone().unwrap_or_else(|| name.to_string());
                let mut call_args = args.to_vec();
                // The Python goal module's `goal-focus` only accepts a chunk
                // name, while ACT-R model bodies commonly pass a chunk-spec
                // list. Define the chunk first and forward its generated name.
                if name.eq_ignore_ascii_case("goal-focus") && remote.defer_load_dispatch() {
                    call_args = self.normalize_goal_focus_args(&call_args)?;
                }
                remote.call_from(c.connection.as_deref(), &call, model, call_args)
            }
        }
    }

    /// Route a tagged trace line to its Environment monitor. If the matching
    /// stream has no monitor (older clients often monitor only `model-trace`),
    /// fall back to `model-trace` so that client still sees the output.
    pub fn deliver_trace(&mut self, line: &str, kind: TraceKind, remote: &mut dyn Remote) {
        let desired = match kind {
            TraceKind::Model => "model-trace",
            TraceKind::Command => "command-trace",
            TraceKind::Warning => "warning-trace",
            TraceKind::General => "general-trace",
        };
        let target = if self.has_trace_monitor(desired) {
            desired
        } else if kind == TraceKind::Command {
            // Lisp's `command-output` only reaches a command-trace monitor.
            // Falling back to model-trace here would make pcomp's parameter
            // block appear in a model-only gate that the Lisp trace omits.
            return;
        } else {
            "model-trace"
        };
        let Some(c) = self.commands.get(target).cloned() else {
            return;
        };
        if c.before.is_empty() && c.after.is_empty() && c.simple.is_empty() {
            return;
        }
        let mut text = line.to_string();
        if !text.ends_with('\n') {
            text.push('\n');
        }
        let args = [Json::Str(text)];
        let _ = self.evaluate(target, None, &args, remote);
    }

    fn has_trace_monitor(&self, name: &str) -> bool {
        self.commands
            .get(name)
            .map(|c| !c.before.is_empty() || !c.after.is_empty() || !c.simple.is_empty())
            .unwrap_or(false)
    }

    fn has_any_trace_monitor(&self) -> bool {
        [
            "model-trace",
            "command-trace",
            "warning-trace",
            "general-trace",
        ]
        .iter()
        .any(|name| self.has_trace_monitor(name))
    }

    /// A warning that is not itself part of the trace.
    fn warn(&self, _msg: &str) {}

    /// Run each registered handler's `check` and return those that will
    /// display the window (`check-with-environment-for-visible-virtuals`,
    /// `tools/visible-virtual.lisp:500`).
    fn vwin_check(&mut self, remote: &mut dyn Remote) -> Vec<String> {
        let handlers = self.vwin_handlers.clone();
        let mut display = Vec::new();
        for h in handlers {
            // The Tcl Environment handler is `process_env_window {model cmd}`
            // and expects the op as one list argument (`PORTING-NOTES` #371).
            let check = [Json::Arr(vec![Json::Str("check".into())])];
            if let Ok(v) = self.evaluate(&h, None, &check, remote) {
                let yes = v
                    .first()
                    .map(|x| !matches!(x, Json::Bool(false) | Json::Null))
                    .unwrap_or(false);
                if yes {
                    display.push(h);
                }
            }
        }
        display
    }

    /// The visible window owned by `model`, if one is open.
    fn window_for(&self, model: &str) -> Option<&VisWindow> {
        self.windows
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(model))
            .map(|(_, window)| window)
    }

    /// The visible window owned by the selected model.
    fn current_window(&self) -> Option<&VisWindow> {
        self.current_model
            .as_deref()
            .and_then(|name| self.window_for(name))
    }

    fn current_window_mut(&mut self) -> Option<&mut VisWindow> {
        let name = self.current_model.clone()?;
        self.windows
            .iter_mut()
            .find(|(key, _)| key.eq_ignore_ascii_case(&name))
            .map(|(_, window)| window)
    }

    /// Find the model that owns a displayed window title. The selected model
    /// wins when titles collide; otherwise model order makes the result stable.
    fn window_owner_by_title(&self, title: &str) -> Option<String> {
        if self
            .current_model
            .as_deref()
            .and_then(|name| self.window_for(name))
            .is_some_and(|window| window.title == title)
        {
            return self.current_model.clone();
        }
        self.model_order
            .iter()
            .find(|name| {
                self.window_for(name)
                    .is_some_and(|window| window.title == title)
            })
            .cloned()
    }

    /// Send a display op to one model's window handlers.
    fn vwin_send_to(&mut self, model: &str, op: &[Json], remote: &mut dyn Remote) {
        let Some(w) = self.window_for(model).cloned() else {
            return;
        };
        for h in w.handlers {
            // Tcl's `process_env_window {model cmd}` takes the op as one list.
            let _ = self.evaluate(&h, Some(model), &[Json::Arr(op.to_vec())], remote);
        }
    }

    /// Add one created window item and emit its display op
    /// (`add-items-to-exp-window`). Returns false when the key is unknown or
    /// already displayed.
    fn add_window_item(&mut self, key: &str, remote: &mut dyn Remote) -> bool {
        let Some(def) = self.engine.as_mut().and_then(|e| e.add_window_item(key)) else {
            return false;
        };
        self.send_window_item(key, def, remote);
        true
    }

    fn send_window_item(&mut self, key: &str, def: WindowItemDef, remote: &mut dyn Remote) {
        let model = self.current_model.clone().unwrap_or_default();
        let title = self.vwin_title();
        if let Some(win) = self.current_window_mut() {
            win.items.push(key.to_string());
        }
        let op = window_item_op(&title, key, def);
        self.vwin_send_to(&model, &op, remote);
    }

    /// Visible windows modify an item by removing and re-adding it
    /// (`visible-virtual.lisp`), so the environment redraws the new geometry.
    fn send_window_modify(&mut self, key: &str, remote: &mut dyn Remote) {
        let Some(def) = self.engine.as_ref().and_then(|e| e.window_item_def(key)) else {
            return;
        };
        let model = self.current_model.clone().unwrap_or_default();
        let title = self.vwin_title();
        self.vwin_send_to(
            &model,
            &[
                Json::Str("remove".into()),
                Json::Str(title.clone()),
                Json::Str(key.to_string()),
            ],
            remote,
        );
        let op = window_item_op(&title, key, def);
        self.vwin_send_to(&model, &op, remote);
    }

    /// The selected model's visible window title (or empty).
    fn vwin_title(&self) -> String {
        self.current_window()
            .map(|w| w.title.clone())
            .unwrap_or_default()
    }

    /// Close and forget one model's visible window.
    fn close_model_window(&mut self, model: &str, remote: &mut dyn Remote) {
        let Some(window) = self.window_for(model).cloned() else {
            return;
        };
        self.vwin_send_to(
            model,
            &[Json::Str("close".into()), Json::Str(window.title)],
            remote,
        );
        self.windows
            .retain(|name, _| !name.eq_ignore_ascii_case(model));
    }

    /// Close every visible experiment window (clear-all / reload).
    fn close_all_windows(&mut self, remote: &mut dyn Remote) {
        let models: Vec<String> = self.windows.keys().cloned().collect();
        for model in models {
            self.close_model_window(&model, remote);
        }
    }

    /// The underlying handler for a built-in command.
    fn invoke(
        &mut self,
        name: &str,
        args: &[Json],
        remote: &mut dyn Remote,
    ) -> Result<Vec<Json>, String> {
        if let Some((param, set)) = self
            .chunk_param_commands
            .get(&name.to_ascii_lowercase())
            .cloned()
        {
            return self.chunk_param_command(&param, set, args);
        }
        match name {
            // The Rust server has no pipe transport. Returning false makes the
            // tutorial client keep using its socket, just as it does when the
            // Lisp server reports that pipes are unavailable.
            "start-pipe-connection" => Ok(vec![Json::Bool(false)]),
            "new-symbol" => {
                self.symbol_count += 1;
                let base = args.first().and_then(|a| a.as_str()).unwrap_or("SYMBOL");
                Ok(vec![Json::Str(format!("{base}{}", self.symbol_count))])
            }
            "current-model" => Ok(vec![self
                .current_model
                .clone()
                .map(Json::Str)
                .unwrap_or(Json::Null)]),
            "set-current-model" => {
                let name = normalize_model_name(args.first().and_then(|a| a.as_str()));
                if let Some(n) = name {
                    self.activate_model(n)?;
                } else {
                    self.current_model = None;
                }
                Ok(vec![Json::Bool(true)])
            }
            "mp-models" => Ok(vec![Json::Arr(
                self.model_order.iter().cloned().map(Json::Str).collect(),
            )]),
            // `add-act-r-command ... nil` signals (`meta-process.lisp:424,
            // :448`): they have no underlying function, only monitors.
            "creating-model" | "deleting-model" | "run-start" | "run-stop" | "reset-start"
            | "reset-step1" | "clear-all-start" => Ok(vec![Json::Bool(true)]),
            "start-stepper" => self.start_stepper(args),
            "stop-stepper" => self.stop_stepper(args),
            "step-stepper" => self.step_stepper(args),
            "update-stepper" => self.update_stepper(args),
            "set-stepper-ready" => self.set_stepper_ready(args),
            "set-stepper-tutoring" => self.set_stepper_tutoring(args),
            "set-stepper-step-all" => self.set_stepper_step_all(args),
            "load-act-r-model" | "load-act-r-code" => {
                let path = args
                    .first()
                    .and_then(|a| a.as_str())
                    .ok_or("load-act-r-model requires a filesystem path")?;
                self.load(path, remote)?;
                Ok(vec![Json::Bool(true)])
            }
            "add-act-r-command" | "remove-act-r-command" => {
                let task_name = args.first().map(json_to_sexp).and_then(|s| match s {
                    Sexp::Sym(n) | Sexp::Str(n) => Some(n),
                    _ => None,
                });
                if let (Some(task_name), Some(eng)) = (task_name, &mut self.engine) {
                    if name == "add-act-r-command" {
                        eng.register_task_command(&task_name);
                    } else {
                        eng.remove_task_command(&task_name);
                    }
                }
                Ok(vec![Json::Bool(true)])
            }
            "define-module" => {
                let module_name = args
                    .first()
                    .and_then(|arg| arg.as_str())
                    .ok_or("define-module requires a module name")?;
                let buffers = args.get(1).cloned().unwrap_or(Json::Null);
                let params = args.get(2).cloned().unwrap_or(Json::Null);
                let interface = args.get(3).cloned().unwrap_or(Json::Null);
                let host = remote
                    .module_host()
                    .ok_or("define-module requires an RPC client connection")?;
                let factory = remote_module::define_module(
                    module_name,
                    &buffers,
                    &params,
                    &interface,
                    host,
                    remote.connection_key(),
                )?;
                self.add_module_factory(Box::new(factory))?;
                Ok(vec![Json::Str(module_name.to_string())])
            }
            "undefine-module" => {
                let module_name = args
                    .first()
                    .and_then(|arg| arg.as_str())
                    .ok_or("undefine-module requires a module name")?;
                Ok(vec![Json::Bool(
                    self.remove_module_factory(module_name).is_ok(),
                )])
            }
            "reset" => {
                self.queue_signal("reset-start", Vec::new());
                self.chunk_specs.borrow_mut().clear();
                self.chunk_meta.clear();
                let load_dispatch = self.load_dispatch_policy();
                let defer_tertiary = load_dispatch.any();
                let multi_marks: Vec<(String, usize)> = if self.is_multi() {
                    self.model_order
                        .iter()
                        .filter_map(|name| {
                            self.engine_for(name)
                                .map(|eng| (name.clone(), eng.out_len()))
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                if self.model_order.is_empty() {
                    if let Some(eng) = &mut self.engine {
                        eng.reset().map_err(|e| e.to_string())?;
                    }
                    for model in &mut self.inactive {
                        model.engine.reset().map_err(|e| e.to_string())?;
                    }
                } else {
                    // ACT-R resets models in meta-process order, not with the
                    // selected model first. The order determines the shared
                    // FIFO sequence for the resulting 0.000 events.
                    for name in self.model_order.clone() {
                        if let Some(eng) = self.engine_mut_for(&name) {
                            eng.set_defer_tertiary_reset(defer_tertiary);
                            eng.reset().map_err(|e| e.to_string())?;
                        }
                        if defer_tertiary {
                            let dispatched = self
                                .dispatch_load_actions(&name, remote)
                                .and_then(|()| self.finish_deferred_tertiary(&name));
                            if let Err(error) = dispatched {
                                if let Some(eng) = self.engine_mut_for(&name) {
                                    eng.set_defer_tertiary_reset(false);
                                }
                                return Err(error);
                            }
                        }
                    }
                }
                if self.is_multi() {
                    // Reset preserves engine trace history. Do not rebuild the
                    // global trace from `out_since(0)`: that would replay every
                    // line already delivered to the client. Append only the
                    // reset output since the marks captured above.
                    self.append_multi_trace_since(&multi_marks);
                    self.global_time_ms = 0;
                    self.global_run_events = 0;
                }
                self.queue_signal("reset-step1", Vec::new());
                // ACT-R's `:testing-module` reset hook fires after the model
                // reset (`model-tester.cl:485`).
                self.invoke_testing_fn(remote);
                Ok(vec![Json::Bool(true)])
            }
            "run" | "run-full-time" | "run-until-time" | "run-n-events" | "step-once" => {
                self.run_cmd(name, args)
            }
            "goal-focus" => {
                let desc = goal_desc(args)?;
                if let Some(eng) = &mut self.engine {
                    eng.goal_focus(&desc).map_err(|e| e.to_string())?;
                }
                Ok(vec![Json::Null])
            }
            "mod-focus" => {
                // `mod-focus` (`goal.lisp:378`): modify the goal buffer's chunk
                // with the given slot/value pairs, passed as one flat list
                // (`'{<slot> <value>}*`).
                let slots = mod_focus_slots(args)?;
                if let Some(eng) = &mut self.engine {
                    eng.mod_focus(&slots);
                }
                Ok(vec![Json::Null])
            }
            "set-parameter-value" => {
                let key = args
                    .first()
                    .and_then(|a| a.as_str())
                    .ok_or("missing parameter")?;
                let val = args.get(1).cloned().unwrap_or(Json::Null);
                let sexp = json_to_sexp(&val);
                if let Some(eng) = &mut self.engine {
                    eng.apply_sgp(key, &sexp).map_err(|e| e.to_string())?;
                }
                Ok(vec![Json::Bool(true)])
            }
            "model-output" | "command-output" | "act-r-output" => {
                if let Some(engine) = &mut self.engine {
                    let text = args.iter().map(json_to_text).collect::<Vec<_>>().join(" ");
                    engine.model_output(&text);
                }
                Ok(vec![Json::Null])
            }
            "print-warning" => {
                if let Some(engine) = &mut self.engine {
                    let text = args.iter().map(json_to_text).collect::<Vec<_>>().join(" ");
                    engine.emit_warning(&text);
                }
                Ok(vec![Json::Null])
            }
            "model-warning" | "model_warning" => {
                if let Some(engine) = &mut self.engine {
                    let text = args.iter().map(json_to_text).collect::<Vec<_>>().join(" ");
                    engine.model_warning_rpc(&text);
                }
                Ok(vec![Json::Null])
            }
            "get-parameter-value" => {
                let key = args
                    .first()
                    .and_then(|a| a.as_str())
                    .ok_or("missing parameter")?;
                let upper = key.to_uppercase();
                let v = self.engine.as_ref().and_then(|e| match upper.as_str() {
                    ":SEED" => Some(match e.seed() {
                        Some((s, c)) => Json::Arr(vec![Json::Int(s as i64), Json::Int(c as i64)]),
                        None => Json::Null,
                    }),
                    ":V" => Some(if e.get_param(":V").as_deref() == Some("T") {
                        Json::Bool(true)
                    } else {
                        Json::Null
                    }),
                    _ => e.get_param(key).map(Json::Str),
                });
                Ok(vec![v.unwrap_or(Json::Null)])
            }
            "set-system-parameter-value" => {
                let key = args
                    .first()
                    .and_then(|a| a.as_str())
                    .ok_or("missing parameter")?
                    .to_uppercase();
                let val = args.get(1).cloned().unwrap_or(Json::Null);
                self.set_system_param(&key, val);
                Ok(vec![Json::Bool(true)])
            }
            "get-system-parameter-value" => {
                let key = args
                    .first()
                    .and_then(|a| a.as_str())
                    .ok_or("missing parameter")?
                    .to_uppercase();
                Ok(vec![self
                    .system_params
                    .get(&key)
                    .cloned()
                    .unwrap_or(Json::Null)])
            }
            "clear-all" => {
                self.queue_signal("clear-all-start", Vec::new());
                for name in self.model_order.clone() {
                    self.queue_signal("deleting-model", vec![Json::Str(name)]);
                }
                self.close_all_windows(remote);
                self.defs.clear();
                self.def_sources.clear();
                self.engine = None;
                self.inactive.clear();
                self.model_order.clear();
                self.current_model = None;
                self.model_files.clear();
                self.last_model_file = None;
                self.global_trace.clear();
                self.global_trace_kinds.clear();
                self.global_trace_levels.clear();
                self.global_trace_pos = 0;
                self.global_time_ms = 0;
                self.global_run_events = 0;
                self.trace_pos = 0;
                self.chunk_specs.borrow_mut().clear();
                self.chunk_meta.clear();
                self.prune_stale_module_factories();
                Ok(vec![Json::Bool(true)])
            }
            "reload" => {
                let path = self
                    .last_model_file
                    .clone()
                    .ok_or_else(|| "No model file recorded to reload.".to_string())?;
                let clears_all = std::fs::read_to_string(&path)
                    .map(|src| model::source_clears_all(&src))
                    .unwrap_or(false);
                if clears_all {
                    // The file begins with `(clear-all)`. ACT-R's `load`
                    // executes it, which also resets the meta-process clock.
                    self.evaluate("clear-all", None, &[], remote)?;
                } else {
                    let replace: Vec<String> = self
                        .def_sources
                        .iter()
                        .enumerate()
                        .filter_map(|(i, src)| {
                            (src.as_deref() == Some(path.as_str()))
                                .then(|| self.defs.get(i).map(|d| d.name.clone()))
                                .flatten()
                        })
                        .collect();
                    for name in &replace {
                        self.queue_signal("deleting-model", vec![Json::Str(name.clone())]);
                        self.close_model_window(name, remote);
                        self.remove_model(name);
                    }
                }
                let created = self.load_file(&path, remote, false)?;
                for name in created {
                    self.queue_signal("creating-model", vec![Json::Str(name)]);
                }
                Ok(vec![Json::Bool(true)])
            }
            // `(sgp :key â€¦)`: a getter when every arg is a keyword, else a
            // setter (`framework/printing.lisp`). `spp`/`sdp` getters are the
            // per-production/sub-symbolic forms; production params are
            // returned as NIL for now.
            "sgp" | "sdp" => {
                // `sdp <chunkâ€¦>` prints each chunk's declarative parameter
                // block. Keyword-only `sdp` remains the parameter getter.
                if name == "sdp"
                    && (args.is_empty()
                        || args
                            .iter()
                            .any(|a| !a.as_str().map(|s| s.starts_with(':')).unwrap_or(false)))
                {
                    let names: Vec<String> = args
                        .iter()
                        .filter_map(|a| a.as_str().map(str::to_string))
                        .collect();
                    if let Some(eng) = &mut self.engine {
                        eng.print_sdp_chunks(&names);
                    }
                    return Ok(vec![Json::Null]);
                }
                let all_keys = !args.is_empty()
                    && args
                        .iter()
                        .all(|a| a.as_str().map(|s| s.starts_with(':')).unwrap_or(false));
                if all_keys {
                    let out: Vec<Json> = args
                        .iter()
                        .map(|a| {
                            let k = a.as_str().unwrap_or("");
                            self.engine
                                .as_ref()
                                .and_then(|e| e.get_param(k))
                                .map(Json::Str)
                                .unwrap_or(Json::Null)
                        })
                        .collect();
                    if name == "sgp" {
                        if let Some(eng) = &mut self.engine {
                            for a in args {
                                if let Some(k) = a.as_str() {
                                    eng.print_sgp_get(k);
                                }
                            }
                        }
                    }
                    Ok(out)
                } else {
                    let mut i = 0;
                    while i + 1 < args.len() {
                        let k = args[i].as_str().unwrap_or("").to_string();
                        let sexp = json_to_sexp(&args[i + 1]);
                        if let Some(eng) = &mut self.engine {
                            eng.apply_sgp(&k, &sexp).map_err(|e| e.to_string())?;
                        }
                        i += 2;
                    }
                    Ok(vec![Json::Null])
                }
            }
            // `spp-fct` (`utility-and-reward-1.lisp:800`): "production
            // :key [value] â€¦". A key followed by a non-key is a *set* â€” the
            // engine has no per-production store, so those fall through to
            // `apply_sgp` as before. Otherwise it is a read: ACT-R returns one
            // value list per production, so the reply is `[[valuesâ€¦]â€¦]` and the
            // client's `no_output("spp", prod, ":u")[0][0]` indexes three deep
            // (`tutorial/python/bst.py:299`).
            "spp" => {
                let mut names: Vec<String> = Vec::new();
                let mut keys: Vec<String> = Vec::new();
                let mut sets: Vec<(String, Json)> = Vec::new();
                let mut i = 0;
                while i < args.len() && !args[i].as_str().unwrap_or("").starts_with(':') {
                    names.push(args[i].as_str().unwrap_or("").to_string());
                    i += 1;
                }
                while i < args.len() {
                    let k = args[i].as_str().unwrap_or("").to_string();
                    if !k.starts_with(':') {
                        i += 1;
                        continue;
                    }
                    if i + 1 < args.len() && !args[i + 1].as_str().unwrap_or("").starts_with(':') {
                        sets.push((k, args[i + 1].clone()));
                        i += 2;
                    } else {
                        keys.push(k);
                        i += 1;
                    }
                }
                if !sets.is_empty() {
                    let mut out = Vec::new();
                    for (k, v) in sets {
                        let sexp = json_to_sexp(&v);
                        if let Some(eng) = &mut self.engine {
                            eng.apply_sgp(&k, &sexp).map_err(|e| e.to_string())?;
                        }
                        out.push(Json::Null);
                    }
                    return Ok(out);
                }
                if self.engine.is_none() {
                    return Ok(vec![Json::Null]);
                }
                if keys.is_empty() {
                    // `(spp <name>â€¦)`: print the full parameter block for each
                    // named (or every) production (`production-parameter-fct`,
                    // `utility-and-reward-1.lisp:678`). The RPC client wraps
                    // this in `no-output`, which drops the printed lines.
                    let prods = if names.is_empty() {
                        self.engine.as_ref().unwrap().production_names()
                    } else {
                        names.clone()
                    };
                    let eng = self.engine.as_mut().unwrap();
                    for n in &prods {
                        eng.print_prod_params_by_name(n);
                    }
                    return Ok(vec![Json::Null]);
                }
                let eng = self.engine.as_ref().unwrap();
                let prods = if names.is_empty() {
                    eng.production_names()
                } else {
                    names
                };
                let results: Vec<Json> = prods
                    .iter()
                    .map(|n| {
                        Json::Arr(
                            keys.iter()
                                .map(|k| {
                                    eng.prod_param(n, k)
                                        .map(|v| sexp_to_json(&v))
                                        .unwrap_or(Json::Null)
                                })
                                .collect(),
                        )
                    })
                    .collect();
                Ok(vec![Json::Arr(results)])
            }
            // `external-no-output` (`framework/printing.lisp:470`): run the
            // named command with its output suppressed and return its value.
            // `bst.py` uses it to read `spp` without printing the report.
            "no-output" => {
                let sub = args
                    .first()
                    .and_then(|a| a.as_str())
                    .ok_or("no-output needs a command name")?
                    .to_string();
                let sub_args: Vec<Json> = args.iter().skip(1).cloned().collect();
                // The suppressed command's trace must not reach the client's
                // monitors â€” but only *its* lines. ACT-R's `no-output` binds the
                // output stream to nothing for the duration of the call, so
                // anything queued before it stays; dropping the whole pending
                // trace instead erased earlier output (a `no-output spp` per
                // trial wiped every previous trial's trace in `bst-*`).
                let mark = self.engine.as_ref().map(|e| e.out_len());
                let out = self.evaluate(&sub, None, &sub_args, remote);
                if let (Some(mark), Some(eng)) = (mark, self.engine.as_mut()) {
                    eng.truncate_out(mark);
                    if self.trace_pos > mark {
                        self.trace_pos = mark;
                    }
                }
                out
            }
            "add-dm" | "add-dm-fct" | "define-chunks" | "define-chunks-fct" => {
                // `(add-dm (name isa type â€¦) â€¦)`; a `-fct` variant takes one
                // list of chunk definitions.
                let is_fct = name.ends_with("-fct");
                let is_dm = name.starts_with("add-dm");
                let chunks: Vec<Json> = if is_fct {
                    match args.first() {
                        Some(Json::Arr(a)) => a.clone(),
                        _ => Vec::new(),
                    }
                } else {
                    args.to_vec()
                };
                let mut extended = Vec::new();
                let mut warnings = Vec::new();
                let mut new_defined = Vec::new();
                let mut names = Vec::new();
                if let Some(m) = self.current_def_mut() {
                    let defined_before = m.defined_chunks.len();
                    for c in &chunks {
                        let Json::Arr(items) = c else { continue };
                        let forms: Vec<Sexp> = items.iter().map(json_to_sexp).collect();
                        let sexp = Sexp::List(forms);
                        if is_dm {
                            let chunk = model::parse_dm_entry(&sexp).map_err(|e| e.to_string())?;
                            // `chunks.lisp:1233`: a slot outside the type is
                            // extended with a print-warning (not a model
                            // warning), so it appears even when style warnings
                            // are disabled.
                            if let Some(ctype) = chunk.ctype.as_deref() {
                                if let Some(ct) = m
                                    .chunk_types
                                    .iter()
                                    .find(|ct| ct.name.eq_ignore_ascii_case(ctype))
                                {
                                    for (slot, _) in &chunk.slots {
                                        if !ct.slots.iter().any(|s| s.eq_ignore_ascii_case(slot)) {
                                            warnings.push(format!(
                                                "Invalid slot {slot} specified when creating chunk {} with type {}.  Extending chunks with slot named {slot}.",
                                                chunk.name, ct.name
                                            ));
                                            extended.push(slot.clone());
                                        }
                                    }
                                }
                            }
                            names.push(chunk.name.clone());
                            m.chunks.push(chunk);
                        } else {
                            let defined = model::define_chunk_table_entry(&sexp, m)
                                .map_err(|e| e.to_string())?;
                            names.push(defined);
                        }
                    }
                    m.apply_chunk_defaults();
                    if !is_dm {
                        new_defined.extend_from_slice(&m.defined_chunks[defined_before..]);
                    }
                }
                if is_dm {
                    self.rebuild_engine_in_place()?;
                } else if let Some(eng) = self.engine.as_mut() {
                    // `define-chunks` only updates the chunk table; rebuilding
                    // would re-arm the reset event and replay trace mid-run.
                    for chunk in &new_defined {
                        eng.add_defined_chunk(chunk).map_err(|e| e.to_string())?;
                    }
                }
                if let Some(eng) = self.engine.as_mut() {
                    for w in warnings {
                        eng.emit_warning(&w);
                    }
                    for s in extended {
                        eng.extend_possible_slots(&s);
                    }
                }
                Ok(vec![Json::Arr(names.into_iter().map(Json::Str).collect())])
            }
            "extend-chunks" => self.extend_chunks_cmd(args),
            "find-matching-chunks" => self.find_matching_chunks_cmd(args),
            "merge-chunks" => self.merge_chunks_cmd(args, remote),
            "chunk-not-storable" => {
                let chunk = args.first().and_then(|arg| arg.as_str()).unwrap_or("");
                let not_storable = self
                    .chunk_meta(chunk)
                    .map(|meta| meta.not_storable)
                    .unwrap_or(false);
                Ok(vec![Json::Bool(not_storable)])
            }
            "make-chunk-immutable" => {
                let chunk = args.first().and_then(|arg| arg.as_str()).unwrap_or("");
                if let Some(meta) = self.chunk_meta_mut(chunk) {
                    meta.immutable = true;
                }
                Ok(vec![Json::Bool(true)])
            }
            "chunk-type" => {
                // `chunk-type-fct` (`framework/chunk-types.lisp:340`): define a
                // chunk type, or print them all with no name. The client sends
                // the `name-and-slots` list as separate args (the `-fct`
                // convention).
                if args.is_empty() {
                    let out = self
                        .engine
                        .as_mut()
                        .map(|e| e.print_chunk_types())
                        .unwrap_or_default();
                    return Ok(vec![Json::Arr(out.into_iter().map(Json::Str).collect())]);
                }
                let forms: Vec<Sexp> = args.iter().map(json_to_sexp).collect();
                let ct = model::parse_chunk_type_spec(&forms).map_err(|e| e.to_string())?;
                let name = ct.name.clone();
                if let Some(m) = self.current_def_mut() {
                    // ACT-R forbids redefinition (it warns); the engine keeps
                    // the latest, as with production redefinition.
                    m.chunk_types
                        .retain(|t| !t.name.eq_ignore_ascii_case(&name));
                    m.chunk_types.push(ct);
                }
                self.rebuild_engine_in_place()?;
                Ok(vec![Json::Str(name)])
            }
            "buffer-read" => {
                let b = args.first().and_then(|a| a.as_str()).unwrap_or("");
                let v = self.engine.as_ref().and_then(|e| e.buffer_read(b));
                Ok(vec![v.map(Json::Str).unwrap_or(Json::Null)])
            }
            "buffer-slot-value" => {
                let b = args.first().and_then(|a| a.as_str()).unwrap_or("");
                let slot = args.get(1).and_then(|a| a.as_str()).unwrap_or("");
                let v = self
                    .engine
                    .as_ref()
                    .and_then(|e| e.buffer_slot_value(b, slot));
                Ok(vec![v.map(Json::Str).unwrap_or(Json::Null)])
            }
            "buffer-status" => {
                let names: Vec<String> = args
                    .iter()
                    .filter_map(|a| a.as_str().map(str::to_string))
                    .collect();
                let out = self
                    .engine
                    .as_mut()
                    .map(|e| e.print_buffer_status(&names))
                    .unwrap_or_default();
                Ok(vec![Json::Arr(out.into_iter().map(Json::Str).collect())])
            }
            "clear-buffer" => {
                let b = args.first().and_then(|a| a.as_str()).unwrap_or("");
                if let Some(eng) = &mut self.engine {
                    eng.clear_buffer_rpc(b);
                }
                Ok(vec![Json::Null])
            }
            "set-buffer-failure" => {
                let buffer = args
                    .first()
                    .and_then(|a| a.as_str())
                    .ok_or("set-buffer-failure needs a buffer")?;
                let ignore_if_full = option(args.get(1), "ignore-if-full")
                    .is_some_and(|value| matches!(value, Json::Bool(true)));
                let requested = option(args.get(1), "requested")
                    .map(|value| !matches!(value, Json::Bool(false) | Json::Null))
                    .unwrap_or(true);
                let ok = self
                    .engine
                    .as_mut()
                    .map(|eng| eng.set_buffer_failure_rpc(buffer, ignore_if_full, requested))
                    .unwrap_or(false);
                Ok(vec![Json::Bool(ok)])
            }
            "set-buffer-chunk" => {
                // `(set-buffer-chunk buffer chunk {requested})`: a named chunk
                // (string) or a spec list.
                let buffer = args
                    .first()
                    .and_then(|a| a.as_str())
                    .ok_or("set-buffer-chunk needs a buffer")?;
                if let Some(eng) = &mut self.engine {
                    match args.get(1) {
                        Some(Json::Str(name)) => eng
                            .set_buffer_chunk_named(buffer, name)
                            .map_err(|e| e.to_string())?,
                        Some(Json::Arr(_)) => {
                            let items = match args.get(1) {
                                Some(Json::Arr(a)) => a,
                                _ => unreachable!(),
                            };
                            let forms: Vec<Sexp> = items.iter().map(json_to_sexp).collect();
                            let desc =
                                model::parse_chunk_desc(&forms).map_err(|e| e.to_string())?;
                            eng.set_buffer_chunk_desc(buffer, &desc)
                                .map_err(|e| e.to_string())?;
                        }
                        _ => {}
                    }
                }
                Ok(vec![Json::Null])
            }
            "mod-buffer-chunk" => {
                let buffer = args
                    .first()
                    .and_then(|a| a.as_str())
                    .ok_or("mod-buffer-chunk needs a buffer")?;
                let items: Vec<Json> = match args.get(1) {
                    Some(Json::Arr(a)) => a.clone(),
                    Some(_) => args[1..].to_vec(),
                    None => Vec::new(),
                };
                let mut mods = Vec::new();
                for pair in items.chunks(2) {
                    let name = pair.first().map(json_to_text).unwrap_or_default();
                    let value = pair
                        .get(1)
                        .map(json_to_sexp)
                        .unwrap_or(Sexp::Sym("NIL".into()));
                    mods.push((name.to_uppercase(), value));
                }
                if let Some(eng) = &mut self.engine {
                    eng.mod_buffer_chunk_rpc(buffer, &mods)
                        .map_err(|e| e.to_string())?;
                }
                Ok(vec![Json::Null])
            }
            "copy-chunk" => {
                let name = args
                    .first()
                    .and_then(|a| a.as_str())
                    .ok_or("copy-chunk needs a chunk name")?;
                let copy = self
                    .engine
                    .as_mut()
                    .map(|e| e.copy_chunk_live_rpc(name))
                    .unwrap_or_default();
                Ok(vec![Json::Str(copy)])
            }
            "mod-chunk" => {
                // `(mod-chunk <name> <slot value> ???)`: modify a named chunk
                // in the chunk table or DM.
                let name = args
                    .first()
                    .and_then(|a| a.as_str())
                    .ok_or("mod-chunk needs a chunk name")?;
                let items: Vec<Json> = match args.get(1) {
                    Some(Json::Arr(a)) => a.clone(),
                    Some(_) => args[1..].to_vec(),
                    None => Vec::new(),
                };
                let mut mods = Vec::new();
                for pair in items.chunks(2) {
                    let slot = pair.first().map(json_to_text).unwrap_or_default();
                    let value = pair
                        .get(1)
                        .map(json_to_sexp)
                        .unwrap_or(Sexp::Sym("NIL".into()));
                    mods.push((slot, value));
                }
                if let Some(eng) = &mut self.engine {
                    eng.mod_chunk_rpc(name, &mods).map_err(|e| e.to_string())?;
                }
                Ok(vec![Json::Null])
            }
            "schedule-set-buffer-chunk" => {
                let buffer = args
                    .first()
                    .and_then(|a| a.as_str())
                    .ok_or("schedule-set-buffer-chunk needs a buffer")?;
                let chunk = match args.get(1) {
                    Some(Json::Str(name)) => NewChunk::Named(name.to_uppercase()),
                    Some(Json::Int(_)) | Some(Json::Float(_)) => {
                        let id = args[1].as_f64().unwrap_or(0.0) as i64;
                        let spec = self
                            .chunk_specs
                            .borrow()
                            .get(id)
                            .ok_or("schedule-set-buffer-chunk needs a valid chunk-spec id")?;
                        spec_new_chunk(spec)
                    }
                    Some(Json::Arr(items)) => {
                        let forms: Vec<Sexp> = items.iter().map(json_to_sexp).collect();
                        let desc = model::parse_chunk_desc(&forms).map_err(|e| e.to_string())?;
                        let record = self
                            .engine
                            .as_ref()
                            .ok_or("schedule-set-buffer-chunk called with no current model")?
                            .chunk_spec_record_from_desc(&desc)?;
                        spec_new_chunk(record)
                    }
                    _ => return Err("schedule-set-buffer-chunk needs a chunk or spec".into()),
                };
                let delay = args.get(2).and_then(|a| a.as_f64()).unwrap_or(0.0);
                let time_in_ms = option(args.get(3), "time-in-ms")
                    .is_some_and(|value| !matches!(value, Json::Bool(false) | Json::Null));
                let delay_ms = if time_in_ms {
                    delay as i64
                } else {
                    (delay * 1000.0).round() as i64
                };
                let priority = priority_from_json(option(args.get(3), "priority"));
                let requested = option(args.get(3), "requested")
                    .map(|value| !matches!(value, Json::Bool(false) | Json::Null))
                    .unwrap_or(true);
                let id = self.next_event_id();
                if let Some(eng) = &mut self.engine {
                    eng.schedule_set_buffer_chunk_rpc(
                        buffer,
                        chunk,
                        delay_ms,
                        priority,
                        requested,
                        Some(id),
                    );
                    Ok(vec![Json::Int(id)])
                } else {
                    Ok(vec![Json::Null])
                }
            }
            "schedule-mod-buffer-chunk" => {
                let buffer = args
                    .first()
                    .and_then(|a| a.as_str())
                    .ok_or("schedule-mod-buffer-chunk needs a buffer")?;
                let mods: Vec<(String, crate::engine::Value)> = if let Some(id) =
                    args.get(1).and_then(|a| a.as_f64())
                {
                    let spec = self
                        .chunk_specs
                        .borrow()
                        .get(id as i64)
                        .ok_or("schedule-mod-buffer-chunk needs a valid chunk-spec id")?;
                    if !spec.negated.is_empty() || !spec.relative.is_empty() {
                        return Err("schedule-mod-buffer-chunk requires a plain chunk-spec".into());
                    }
                    spec.slots
                } else {
                    let items: Vec<Json> = match args.get(1) {
                        Some(Json::Arr(a)) => a.clone(),
                        Some(_) => args[1..].to_vec(),
                        None => Vec::new(),
                    };
                    let mut mods = Vec::new();
                    for pair in items.chunks(2) {
                        let name = pair.first().map(json_to_text).unwrap_or_default();
                        let value = pair
                            .get(1)
                            .map(remote_module::json_to_value)
                            .unwrap_or(crate::engine::Value::Nil);
                        mods.push((name.to_uppercase(), value));
                    }
                    mods
                };
                let delay = args.get(2).and_then(|a| a.as_f64()).unwrap_or(0.0);
                let time_in_ms = option(args.get(3), "time-in-ms")
                    .is_some_and(|value| !matches!(value, Json::Bool(false) | Json::Null));
                let delay_ms = if time_in_ms {
                    delay as i64
                } else {
                    (delay * 1000.0).round() as i64
                };
                let priority = priority_from_json(option(args.get(3), "priority"));
                let module = option(args.get(3), "module")
                    .map(json_to_text)
                    .unwrap_or_else(|| "NONE".into())
                    .to_uppercase();
                let id = self.next_event_id();
                if let Some(eng) = &mut self.engine {
                    eng.schedule_mod_buffer_chunk_rpc(
                        buffer,
                        &mods,
                        delay_ms,
                        &module,
                        priority,
                        Some(id),
                    );
                    Ok(vec![Json::Int(id)])
                } else {
                    Ok(vec![Json::Null])
                }
            }
            "extend-possible-slots" => {
                for arg in args {
                    if let Some(slot) = arg.as_str() {
                        if let Some(eng) = &mut self.engine {
                            eng.extend_possible_slots(slot);
                        }
                    }
                }
                Ok(vec![Json::Null])
            }
            "chunk-p" => {
                let n = args.first().and_then(|a| a.as_str()).unwrap_or("");
                let v = self.engine.as_ref().map(|e| e.chunk_p(n)).unwrap_or(false);
                Ok(vec![Json::Bool(v)])
            }
            "chunk-copied-from" => {
                let n = args.first().and_then(|a| a.as_str()).unwrap_or("");
                let v = self.engine.as_ref().and_then(|e| e.chunk_copied_from(n));
                Ok(vec![v.map(Json::Str).unwrap_or(Json::Null)])
            }
            "chunk-slot-value" => {
                let n = args.first().and_then(|a| a.as_str()).unwrap_or("");
                let s = args.get(1).and_then(|a| a.as_str()).unwrap_or("");
                let v = self
                    .engine
                    .as_ref()
                    .and_then(|e| e.chunk_slot_live_value(n, s));
                Ok(vec![v.map(Json::Str).unwrap_or(Json::Null)])
            }
            "act-r-random" => {
                let v = args.first().cloned().unwrap_or(Json::Int(1));
                let out = match (self.engine.as_mut(), v) {
                    (Some(eng), Json::Int(n)) => Json::Int(eng.random_int_rpc(n)),
                    (Some(eng), Json::Float(x)) => Json::Float(eng.random_float_rpc(x)),
                    _ => Json::Null,
                };
                Ok(vec![out])
            }
            "permute-list" => {
                let items = match args.first() {
                    Some(Json::Arr(a)) => a.clone(),
                    _ => Vec::new(),
                };
                let out = match self.engine.as_mut() {
                    // ACT-R's `permute-list` (`random.lisp:562`) picks a random
                    // element each pass and removes it, and the step form runs
                    // *before* the end test â€” so the final single-element pass
                    // still draws (`(nth (act-r-random (length temp)) temp)`)
                    // and an n-element list consumes n draws. Fisher-Yates
                    // consumes n-1, which left the stream one draw behind.
                    Some(eng) => {
                        let mut temp = items;
                        let mut result = Vec::with_capacity(temp.len());
                        while !temp.is_empty() {
                            let i = eng.random_int_rpc(temp.len() as i64) as usize;
                            // `(cons item result)`: each pick goes on the front.
                            result.insert(0, temp.remove(i));
                        }
                        result
                    }
                    None => items,
                };
                Ok(vec![Json::Arr(out)])
            }
            "schedule-event-relative" | "schedule-event-now" | "schedule-event" => {
                let id = self.schedule_event_cmd(name, args);
                Ok(vec![id.map(Json::Int).unwrap_or(Json::Null)])
            }
            "schedule-event-after-module" => {
                let after_module = args
                    .first()
                    .and_then(|arg| arg.as_str())
                    .ok_or("schedule-event-after-module needs a module")?;
                let action = args
                    .get(1)
                    .and_then(|arg| arg.as_str())
                    .ok_or("schedule-event-after-module needs an action")?;
                let options = args.get(2);
                let params: Vec<Sexp> = match option(options, "params") {
                    Some(Json::Arr(items)) => items.iter().map(json_to_sexp).collect(),
                    _ => Vec::new(),
                };
                let maintenance = option(options, "maintenance")
                    .is_some_and(|value| matches!(value, Json::Bool(true)));
                let include_maintenance = option(options, "include-maintenance")
                    .is_some_and(|value| matches!(value, Json::Bool(true)));
                let delay = option(options, "delay")
                    .map(|value| !matches!(value, Json::Bool(false) | Json::Null))
                    .unwrap_or(true);
                let id = self.next_event_id();
                let remote_action = self.command_is_remote(action);
                if let Some(eng) = &mut self.engine {
                    if remote_action {
                        eng.register_task_command(action);
                    }
                    eng.schedule_after_module_rpc(
                        after_module,
                        action,
                        &params,
                        maintenance,
                        include_maintenance,
                        delay,
                        id,
                    );
                    Ok(vec![Json::Int(id)])
                } else {
                    Ok(vec![Json::Null])
                }
            }
            "schedule-break" | "schedule-break-relative" => {
                self.schedule_break_cmd(name == "schedule-break-relative", args);
                Ok(vec![Json::Null])
            }
            "delete-event" => {
                let id = args
                    .first()
                    .and_then(|arg| arg.as_f64())
                    .map(|value| value as i64);
                let mut removed = false;
                if let Some(id) = id {
                    if let Some(engine) = &mut self.engine {
                        removed |= engine.delete_event(id);
                    }
                    for model in &mut self.inactive {
                        removed |= model.engine.delete_event(id);
                    }
                }
                Ok(vec![Json::Bool(removed)])
            }
            "define-chunk-spec" => {
                let forms: Vec<Sexp> = args.iter().map(json_to_sexp).collect();
                let desc = model::parse_chunk_desc(&forms).map_err(|e| e.to_string())?;
                let record = self
                    .engine
                    .as_ref()
                    .ok_or("define-chunk-spec called with no current model")?
                    .chunk_spec_record_from_desc(&desc)?;
                let id = self.chunk_specs.borrow_mut().insert(record);
                Ok(vec![Json::Int(id)])
            }
            "chunk-spec-to-chunk-def" => {
                let id = args
                    .first()
                    .and_then(|arg| arg.as_f64())
                    .map(|value| value as i64);
                let def = id
                    .and_then(|id| self.chunk_specs.borrow().get(id))
                    .and_then(|spec| {
                        if !spec.negated.is_empty() || !spec.relative.is_empty() {
                            return None;
                        }
                        let mut items = Vec::new();
                        if !spec.ctype.is_empty() {
                            items.push(Json::Str("ISA".into()));
                            items.push(Json::Str(spec.ctype));
                        }
                        for (slot, value) in &spec.slots {
                            items.push(Json::Str(slot.clone()));
                            items.push(remote_module::value_to_json(value));
                        }
                        if items.is_empty() {
                            items.push(Json::Str("ISA".into()));
                            items.push(Json::Str("CHUNK".into()));
                        }
                        Some(Json::Arr(items))
                    })
                    .unwrap_or(Json::Null);
                Ok(vec![def])
            }
            "release-chunk-spec-id" => {
                let removed = args
                    .first()
                    .and_then(|arg| arg.as_f64())
                    .map(|value| self.chunk_specs.borrow_mut().remove(value as i64))
                    .unwrap_or(false);
                Ok(vec![Json::Bool(removed)])
            }
            "record-history" => {
                let names: Vec<String> = args
                    .iter()
                    .filter_map(|a| a.as_str().map(str::to_string))
                    .collect();
                for n in &names {
                    let key = n.to_uppercase();
                    if key == "TRACE-HISTORY" && self.hist_recording.insert(key.clone()) {
                        // A fresh recording starts empty.
                        self.hist_trace.clear();
                    } else {
                        self.hist_recording.insert(key);
                    }
                }
                // `record-history` with buffer names drives the BOLD predictor;
                // the history names enable their engine-side recorders.
                if let Some(eng) = &mut self.engine {
                    eng.record_history_names(&names);
                }
                Ok(vec![Json::Null])
            }
            "stop-recording-history" => {
                let names: Vec<String> = args
                    .iter()
                    .filter_map(|a| a.as_str().map(str::to_string))
                    .collect();
                for n in &names {
                    self.hist_recording.remove(&n.to_uppercase());
                }
                if let Some(eng) = &mut self.engine {
                    eng.stop_recording_history_names(&names);
                }
                Ok(vec![Json::Null])
            }
            "history-data-available" => {
                let name = args
                    .first()
                    .and_then(|a| a.as_str())
                    .unwrap_or("")
                    .to_uppercase();
                let detail = (name == "TRACE-HISTORY").then(|| args.get(3)).flatten();
                let any = self
                    .history_records(&name)
                    .map(|r| {
                        !filter_history_records(r, args.get(1), args.get(2), detail).is_empty()
                    })
                    .unwrap_or(false);
                // Return *no values* when there is no data, not `[false]`.
                // The Tcl Environment tests the result with
                // `if {$any == "nil" || $any == ""}`, so a JSON false looks
                // like data and sends it into the incremental fetch path.
                if any {
                    Ok(vec![Json::Bool(true)])
                } else {
                    Ok(Vec::new())
                }
            }
            // Start an incremental transfer of a history stream: returns an id
            // whose chunks are fetched with `get-incremental-history-data`.
            // A non-false third arg names a saved file to load instead of the
            // live data.
            "start-incremental-history-data" => {
                let name = args
                    .first()
                    .and_then(|a| a.as_str())
                    .unwrap_or("")
                    .to_uppercase();
                let size = args
                    .get(1)
                    .and_then(|a| a.as_f64())
                    .map(|v| v.max(1.0) as usize)
                    .unwrap_or(16000);
                let file = match args.get(2) {
                    Some(Json::Str(s))
                        if !s.is_empty()
                            && !s.eq_ignore_ascii_case("false")
                            && !s.eq_ignore_ascii_case("null") =>
                    {
                        Some(s.clone())
                    }
                    _ => None,
                };
                let (comment, records) = if let Some(f) = file {
                    let text = std::fs::read_to_string(&f)
                        .map_err(|e| format!("start-incremental-history-data: {e}"))?;
                    if text.trim().is_empty() {
                        return Ok(vec![Json::Null]);
                    }
                    match parse_saved_history(&text) {
                        Some((comment, records)) if !records.is_empty() => {
                            (Some(comment.unwrap_or_default()), records)
                        }
                        _ => return Ok(vec![Json::Null]),
                    }
                } else {
                    match self.history_records(&name) {
                        Some(r) if !r.is_empty() => (None, r),
                        _ => return Ok(vec![Json::Null]),
                    }
                };
                let detail = (name == "TRACE-HISTORY").then(|| args.get(5)).flatten();
                let records = filter_history_records(records, args.get(3), args.get(4), detail);
                if records.is_empty() {
                    return Ok(vec![Json::Null]);
                }
                let comment = comment.map(|c| Json::Str(c).write());
                self.hist_next_id += 1;
                let id = self.hist_next_id;
                self.hist_jobs.insert(
                    id,
                    HistJob {
                        chunks: chunk_records(&records, size),
                        next: 0,
                        comment,
                    },
                );
                Ok(vec![Json::Int(id as i64)])
            }
            // The next chunk of an incremental transfer (empty string when
            // done).
            "get-incremental-history-data" => {
                let id = args.first().and_then(|a| a.as_f64()).unwrap_or(0.0) as u64;
                if let Some(job) = self.hist_jobs.get_mut(&id) {
                    if let Some(comment) = job.comment.take() {
                        return Ok(vec![Json::Str(comment)]);
                    }
                    if job.next < job.chunks.len() {
                        let chunk = job.chunks[job.next].clone();
                        job.next += 1;
                        return Ok(vec![Json::Str(chunk)]);
                    }
                    self.hist_jobs.remove(&id);
                }
                // End of an incremental transfer.  Return *no values*, which
                // serializes as `"result": []`.  The Tcl Environment's
                // `get_incremental_history` loops on `while {$start != ""}`;
                // a `[""]` result would arrive there as `{}` and never end,
                // leaving the Text Trace window stuck on "Collecting Data".
                Ok(Vec::new())
            }
            // Write a history stream to a file.
            "save-history-data" => {
                let name = args
                    .first()
                    .and_then(|a| a.as_str())
                    .unwrap_or("")
                    .to_uppercase();
                let file = args.get(1).and_then(|a| a.as_str()).unwrap_or("");
                let Some(records) = self.history_records(&name) else {
                    return Ok(vec![Json::Bool(false)]);
                };
                let detail = (name == "TRACE-HISTORY").then(|| args.get(5)).flatten();
                let records = filter_history_records(records, args.get(3), args.get(4), detail);
                if records.is_empty() || file.is_empty() {
                    return Ok(vec![Json::Bool(false)]);
                }
                let data = crate::json::parse(&format!("[{}]", records.join(",")))
                    .unwrap_or_else(|_| Json::Arr(Vec::new()));
                let comment = args
                    .get(2)
                    .and_then(|a| a.as_str())
                    .unwrap_or("")
                    .to_string();
                let version = self
                    .engine
                    .as_ref()
                    .map(|e| e.act_r_version())
                    .unwrap_or_default();
                let payload = Json::Obj(vec![
                    ("name".into(), Json::Str(name.clone())),
                    ("date".into(), Json::Str("unknown".into())),
                    ("version".into(), Json::Str(version)),
                    ("comment".into(), Json::Str(comment)),
                    ("data".into(), data),
                ]);
                match std::fs::write(file, payload.write()) {
                    Ok(()) => Ok(vec![Json::Bool(true)]),
                    Err(e) => Err(format!("save-history-data: {e}")),
                }
            }
            "predict-bold-response" => {
                if let Some(eng) = &mut self.engine {
                    eng.print_bold();
                }
                Ok(vec![Json::Null])
            }
            "mp-time" | "mp-time-ms" | "get-time" => {
                // `mp-time` is the meta-process clock. In a multi-model run
                // the current engine can be an inactive model whose own clock
                // has not advanced, so use the shared session clock.
                let v = self.time_secs();
                match name {
                    "mp-time-ms" | "get-time" => Ok(vec![Json::Int((v * 1000.0).round() as i64)]),
                    _ => Ok(vec![Json::Float(v)]),
                }
            }
            // --- R3 output commands -----------------------------------------
            // Each returns the printed chunk names; the reply wraps the single
            // return value in a list (`actr.py:88` returns `results[1:]`).
            "buffer-chunk" => {
                let mut names: Vec<String> = args
                    .iter()
                    .filter_map(|a| a.as_str().map(str::to_string))
                    .collect();
                let all = names.is_empty();
                if all {
                    names = self
                        .engine
                        .as_ref()
                        .map(|e| e.buffer_names())
                        .unwrap_or_default();
                    // `model-buffers` does not include the extended-motor
                    // per-hand buffers in the plain `(buffer-chunk)` report.
                    names.retain(|n| !matches!(n.as_str(), "MANUAL-LEFT" | "MANUAL-RIGHT"));
                }
                let out = self
                    .engine
                    .as_mut()
                    .map(|e| {
                        if all {
                            e.print_buffer_headers(&names)
                        } else {
                            e.print_buffer_chunk(&names)
                        }
                    })
                    .unwrap_or_default();
                if all {
                    // `(buffer-chunk)` returns `((buffer chunk) ...)`, omitting
                    // the chunk name when the buffer is empty.
                    let list: Vec<Json> = names
                        .iter()
                        .zip(out)
                        .map(|(buffer, chunk)| {
                            let mut pair = vec![Json::Str(buffer.clone())];
                            if !chunk.is_empty() {
                                pair.push(Json::Str(chunk));
                            }
                            Json::Arr(pair)
                        })
                        .collect();
                    return Ok(vec![Json::Arr(list)]);
                }
                // An empty buffer prints/returns `nil`.
                let list: Vec<Json> = out
                    .into_iter()
                    .map(|n| {
                        if n.is_empty() {
                            Json::Null
                        } else {
                            Json::Str(n)
                        }
                    })
                    .collect();
                Ok(vec![Json::Arr(list)])
            }
            "dm" => {
                let names: Vec<String> = args
                    .iter()
                    .filter_map(|a| a.as_str().map(str::to_string))
                    .collect();
                let out = self
                    .engine
                    .as_mut()
                    .map(|e| e.print_dm(&names))
                    .unwrap_or_default();
                Ok(vec![Json::Arr(out.into_iter().map(Json::Str).collect())])
            }
            "sdm" => {
                let spec: Vec<String> = args
                    .iter()
                    .filter_map(|a| a.as_str().map(str::to_string))
                    .collect();
                let out = self
                    .engine
                    .as_mut()
                    .map(|e| e.print_sdm(&spec))
                    .unwrap_or_default();
                Ok(vec![Json::Arr(out.into_iter().map(Json::Str).collect())])
            }
            "pprint-chunks" | "pprint-chunks-fct" => {
                let mut names: Vec<String> = Vec::new();
                for a in args {
                    match a {
                        Json::Arr(items) => names
                            .extend(items.iter().filter_map(|x| x.as_str().map(str::to_string))),
                        _ => {
                            if let Some(s) = a.as_str() {
                                names.push(s.to_string());
                            }
                        }
                    }
                }
                let out = self
                    .engine
                    .as_mut()
                    .map(|e| e.print_pprint_chunks(&names))
                    .unwrap_or_default();
                Ok(vec![Json::Arr(out.into_iter().map(Json::Str).collect())])
            }
            // --- Environment viewers ---------------------------------------
            "act-r-version" => Ok(vec![Json::Str(
                self.engine
                    .as_ref()
                    .map(|e| e.act_r_version())
                    .unwrap_or_default(),
            )]),
            "all-productions" => Ok(vec![Json::Arr(strings(
                self.engine.as_ref().map(|e| e.all_production_names()),
            ))]),
            "buffers" | "model-buffers" => Ok(vec![Json::Arr(strings(
                self.engine.as_ref().map(|e| e.buffer_names()),
            ))]),
            "chunks" => Ok(vec![Json::Arr(strings(
                self.engine.as_ref().map(|e| e.dm_chunk_names()),
            ))]),
            "multi-buffer-p" => {
                let buffer = args.first().and_then(|a| a.as_str()).unwrap_or("");
                let multi = self
                    .engine
                    .as_ref()
                    .is_some_and(|e| e.is_multi_buffer(buffer));
                Ok(vec![Json::Bool(multi)])
            }
            "get-m-buffer-chunks" => {
                let buffer = args.first().and_then(|a| a.as_str()).unwrap_or("");
                let names = self
                    .engine
                    .as_ref()
                    .map(|e| e.multi_buffer_chunks(buffer))
                    .unwrap_or_default();
                Ok(vec![Json::Arr(strings(Some(names)))])
            }
            "used-production-buffers" => Ok(vec![Json::Arr(strings(
                self.engine.as_ref().map(|e| e.used_production_buffers()),
            ))]),
            "chunk-filled-slots-list" => {
                let name = args.first().and_then(|a| a.as_str()).unwrap_or("");
                let slots = self
                    .engine
                    .as_ref()
                    .map(|e| e.chunk_filled_slots(name))
                    .unwrap_or_default();
                Ok(vec![Json::Arr(strings(Some(slots)))])
            }
            "printed-chunk" => {
                let name = args.first().and_then(|a| a.as_str()).unwrap_or("");
                let text = self
                    .engine
                    .as_ref()
                    .and_then(|e| e.printed_chunk(name))
                    .unwrap_or_default();
                Ok(vec![Json::Str(text)])
            }
            // The filter dropdown's choices, each a space-joined slot-list
            // string with the `_none_` sentinel first.
            "dm-slot-filters" => Ok(vec![Json::Arr(strings(Some(
                self.engine
                    .as_ref()
                    .map(|e| e.dm_slot_filters())
                    .unwrap_or_else(|| vec!["_none_".to_string()]),
            )))]),
            "filter-dm-chunks" => {
                // The Environment sends the chosen filter as one string
                // ("SLOT1 SLOT2"); a list is accepted too.
                let filter: Vec<String> = match args.first() {
                    Some(Json::Arr(a)) => a
                        .iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect(),
                    Some(Json::Str(s)) if !s.eq_ignore_ascii_case("_none_") && s != "null" => {
                        s.split_whitespace().map(str::to_string).collect()
                    }
                    _ => Vec::new(),
                };
                let names = self
                    .engine
                    .as_ref()
                    .map(|e| e.filter_dm_chunks(&filter))
                    .unwrap_or_default();
                Ok(vec![Json::Arr(strings(Some(names)))])
            }
            // `dm-chunk-details` (`environment-cmds.lisp`): the chunk's
            // declarative parameter block followed by its printed form.
            "dm-chunk-details" => {
                let name = args.first().and_then(|a| a.as_str()).unwrap_or("");
                let text = self.engine.as_mut().map(|e| {
                    let sdp = e.capture_sdp_text(name);
                    let chunk = e.printed_chunk(name).unwrap_or_default();
                    format!("{sdp}\n{chunk}")
                });
                Ok(vec![Json::Str(text.unwrap_or_default())])
            }
            "dm-whynot-text" => {
                let name = args.first().and_then(|a| a.as_str()).unwrap_or("");
                let text = self
                    .engine
                    .as_mut()
                    .map(|e| e.capture_whynot_dm_text(name))
                    .unwrap_or_default();
                Ok(vec![Json::Str(text)])
            }
            // `production-details` (`environment-cmds.lisp`): `spp` followed
            // by the printed production.
            "production-details" => {
                let name = args.first().and_then(|a| a.as_str()).unwrap_or("");
                let text = self.engine.as_mut().map(|e| {
                    let spp = e.capture_spp_text(name);
                    let prod = e.printed_production(name).unwrap_or_default();
                    format!("{spp}\n{prod}")
                });
                Ok(vec![Json::Str(text.unwrap_or_default())])
            }
            // "Time: T" then the `whynot` report (suppressed from the trace).
            "whynot-text" => {
                let name = args
                    .first()
                    .and_then(|a| a.as_str())
                    .unwrap_or("")
                    .to_string();
                let mark = self.engine.as_ref().map(|e| e.out_len()).unwrap_or(0);
                let time = self.engine.as_ref().map(|e| e.time_secs()).unwrap_or(0.0);
                let names = [Json::Str(name)];
                let _ = self.evaluate("whynot", None, &names, remote);
                let body = self
                    .engine
                    .as_ref()
                    .map(|e| e.out_text_since(mark))
                    .unwrap_or_default();
                if let Some(eng) = self.engine.as_mut() {
                    eng.truncate_out(mark);
                    if self.trace_pos > mark {
                        self.trace_pos = mark;
                    }
                }
                Ok(vec![Json::Str(format!("Time: {time:.3}\n{body}"))])
            }
            "printed-buffer-chunk" => {
                let name = args.first().and_then(|a| a.as_str()).unwrap_or("");
                let text = self
                    .engine
                    .as_mut()
                    .map(|e| e.printed_buffer_chunk(name))
                    .unwrap_or_default();
                Ok(vec![Json::Str(text)])
            }
            "printed-buffer-status" => {
                let name = args.first().and_then(|a| a.as_str()).unwrap_or("");
                let text = self
                    .engine
                    .as_mut()
                    .map(|e| e.printed_buffer_status(name))
                    .unwrap_or_default();
                Ok(vec![Json::Str(text)])
            }
            "printed-visicon" => {
                let out = self
                    .engine
                    .as_mut()
                    .map(|e| e.print_visicon_rpc(false, None))
                    .unwrap_or_default();
                Ok(vec![Json::Str(out.join("\n"))])
            }
            "printed-audicon" => {
                let out = self
                    .engine
                    .as_ref()
                    .map(|e| e.printed_audicon().join("\n"))
                    .unwrap_or_default();
                Ok(vec![Json::Str(out)])
            }
            "production-graph-all"
            | "production-graph-freq"
            | "production-graph-cycles"
            | "production-graph-u-cycles"
            | "production-graph-runs"
            | "production-graph-u-runs"
            | "production-graph-utility" => {
                let mode = match name {
                    "production-graph-freq" => ProductionGraphMode::Frequencies,
                    "production-graph-cycles" => ProductionGraphMode::Cycles,
                    "production-graph-u-cycles" => ProductionGraphMode::UniqueCycles,
                    "production-graph-runs" => ProductionGraphMode::Runs,
                    "production-graph-u-runs" => ProductionGraphMode::UniqueRuns,
                    "production-graph-utility" => ProductionGraphMode::Utilities,
                    _ => ProductionGraphMode::All,
                };
                let data = self
                    .engine
                    .as_ref()
                    .map(|e| e.production_graph_data(mode).to_json())
                    .unwrap_or(Json::Null);
                Ok(vec![data])
            }
            // The production transition graph (nodes + counted edges) for the
            // Environment's Production Graph view.
            "production-graph" => {
                let (nodes, edges) = self
                    .engine
                    .as_ref()
                    .map(|e| e.production_graph())
                    .unwrap_or_default();
                Ok(vec![Json::Arr(vec![
                    Json::Arr(nodes.into_iter().map(Json::Str).collect()),
                    Json::Arr(
                        edges
                            .into_iter()
                            .map(|(a, b, c)| {
                                Json::Arr(vec![Json::Str(a), Json::Str(b), Json::Int(c as i64)])
                            })
                            .collect(),
                    ),
                ])])
            }
            // The parameter viewer: modules, their parameters, and each
            // parameter's current value (see `Engine::module_parameters`).
            "sorted-module-names" => {
                let mut modules: Vec<String> = self
                    .engine
                    .as_ref()
                    .map(|e| e.module_names().iter().map(|m| m.to_string()).collect())
                    .unwrap_or_default();
                modules.sort();
                Ok(vec![Json::Arr(strings(Some(modules)))])
            }
            "modules-with-parameters" => {
                let mut modules: Vec<String> = self
                    .engine
                    .as_ref()
                    .map(|e| {
                        e.module_parameters()
                            .into_iter()
                            .map(|(m, _)| m.to_string())
                            .collect()
                    })
                    .unwrap_or_default();
                modules.sort();
                Ok(vec![Json::Arr(strings(Some(modules)))])
            }
            "modules-parameters" => {
                let module = args
                    .first()
                    .and_then(|a| a.as_str())
                    .unwrap_or("")
                    .to_lowercase();
                let params: Vec<String> = self
                    .engine
                    .as_ref()
                    .map(|e| {
                        e.module_parameters()
                            .into_iter()
                            .find(|(m, _)| *m == module)
                            .map(|(_, p)| p.into_iter().map(str::to_string).collect())
                            .unwrap_or_default()
                    })
                    .unwrap_or_default();
                Ok(vec![Json::Arr(strings(Some(params)))])
            }
            "printed-parameter-details" => {
                let param = args.first().and_then(|a| a.as_str()).unwrap_or("");
                let text = self
                    .engine
                    .as_mut()
                    .map(|e| e.capture_parameter_details(param))
                    .unwrap_or_default();
                Ok(vec![Json::Str(text)])
            }
            // --- R4 device / vision / motor ---------------------------------
            // Each feature arg is a flat `[slot, value, â€¦]` list.
            "add-visicon-features" => {
                let specs: Vec<Vec<(String, Sexp)>> = args.iter().map(flat_slots).collect();
                let names: Vec<Json> = specs
                    .iter()
                    .map(|s| match &mut self.engine {
                        Some(e) => Json::Str(e.add_visicon(s)),
                        None => Json::Null,
                    })
                    .collect();
                // One feature returns its name; several return a list.
                if names.len() == 1 {
                    Ok(names)
                } else {
                    Ok(vec![Json::Arr(names)])
                }
            }
            "modify-visicon-features" => {
                // A client sends one list argument; the spec harness flattens
                // a single list into separate arguments.
                let lists: Vec<Vec<Json>> =
                    if args.first().map(|a| matches!(a, Json::Arr(_))) == Some(true) {
                        args.iter()
                            .filter_map(|a| match a {
                                Json::Arr(x) => Some(x.clone()),
                                _ => None,
                            })
                            .collect()
                    } else {
                        vec![args.to_vec()]
                    };
                for items in lists {
                    let name = items.first().map(json_to_text).unwrap_or_default();
                    let mut mods: Vec<(String, Sexp)> = Vec::new();
                    let mut i = 1;
                    while i + 1 < items.len() {
                        let k = json_to_text(&items[i]).to_uppercase();
                        mods.push((k, json_to_sexp(&items[i + 1])));
                        i += 2;
                    }
                    if let Some(eng) = &mut self.engine {
                        eng.queue_visicon_modify_sexp(&name, &mods);
                    }
                }
                Ok(vec![Json::Null])
            }
            "delete-visicon-features" => {
                for a in args {
                    let name = json_to_text(a);
                    if let Some(eng) = &mut self.engine {
                        eng.remove_visicon(&name);
                    }
                }
                Ok(vec![Json::Null])
            }
            "delete-all-visicon-features" => {
                if let Some(eng) = &mut self.engine {
                    eng.clear_visicon();
                }
                Ok(vec![Json::Null])
            }
            "print-visicon" => {
                if let Some(eng) = &mut self.engine {
                    eng.print_visicon_rpc(true, None);
                }
                Ok(vec![Json::Null])
            }
            "set-visual-center-point" => {
                let x = args.first().and_then(|a| a.as_f64()).unwrap_or(0.0);
                let y = args.get(1).and_then(|a| a.as_f64()).unwrap_or(0.0);
                if let Some(eng) = &mut self.engine {
                    eng.set_visual_center_point(x as f32, y as f32);
                }
                Ok(vec![Json::Arr(vec![Json::Float(x), Json::Float(y)])])
            }
            "new-tone-sound" => {
                // `new-tone-sound <freq> <duration> [onset] [time-in-ms]`
                // (`audio.lisp:778`): the last argument says whether *both*
                // numbers are milliseconds; otherwise they are seconds
                // (`safe-seconds->ms`). Duration is not optional-passed in ms
                // here â€” `(new-tone-sound 100 .1)` is 100 ms, so truncating
                // the seconds value to an integer gave a zero-length sound and
                // its `audio-event-ended` landed before the buffer was stuffed.
                let freq = args.first().and_then(|a| a.as_f64()).unwrap_or(0.0) as i64;
                let duration = args.get(1).and_then(|a| a.as_f64()).unwrap_or(0.0);
                let onset = args.get(2).and_then(|a| a.as_f64()).unwrap_or(0.0);
                let in_ms = args
                    .get(3)
                    .map(|a| matches!(a, Json::Bool(true)))
                    .unwrap_or(false);
                let (duration_ms, onset_ms) = if in_ms {
                    (duration as i64, onset as i64)
                } else {
                    (
                        (duration * 1000.0).round() as i64,
                        (onset * 1000.0).round() as i64,
                    )
                };
                if let Some(eng) = &mut self.engine {
                    eng.new_tone_sound_rpc(freq, duration_ms, onset_ms);
                }
                Ok(vec![Json::Null])
            }
            "new-ongoing-sound" => {
                // `new-ongoing-sound content delay recode [onset location
                // kind time-in-ms other-features...]` (`audio.lisp:840`).
                let content = match args.first().map(json_to_sexp) {
                    Some(crate::sexpr::Sexp::Str(s)) => s,
                    Some(crate::sexpr::Sexp::Sym(s)) => s,
                    _ => String::new(),
                };
                let delay = args.get(1).and_then(|a| a.as_f64()).unwrap_or(0.0);
                let recode = args.get(2).and_then(|a| a.as_f64()).unwrap_or(0.0);
                let onset = args.get(3).and_then(|a| a.as_f64());
                let location = args
                    .get(4)
                    .map(json_to_text)
                    .unwrap_or_else(|| "EXTERNAL".to_string());
                let kind = args
                    .get(5)
                    .map(json_to_text)
                    .unwrap_or_else(|| "SPEECH".to_string());
                let in_ms = args
                    .get(6)
                    .map(|a| matches!(a, Json::Bool(true)))
                    .unwrap_or(false);
                let (delay_ms, recode_ms, onset_ms) = if in_ms {
                    (delay as i64, recode as i64, onset.map(|v| v as i64))
                } else {
                    (
                        (delay * 1000.0).round() as i64,
                        (recode * 1000.0).round() as i64,
                        onset.map(|v| (v * 1000.0).round() as i64),
                    )
                };
                let other: Vec<crate::sexpr::Sexp> =
                    args.iter().skip(7).map(json_to_sexp).collect();
                let id = self
                    .engine
                    .as_mut()
                    .map(|e| {
                        e.new_ongoing_sound_rpc(
                            content, delay_ms, recode_ms, onset_ms, location, kind, &other,
                        )
                    })
                    .transpose()
                    .map_err(|e| e.to_string())?
                    .unwrap_or(0);
                Ok(vec![Json::Int(id)])
            }
            "end-ongoing-sound" => {
                let id = args.first().and_then(|a| a.as_f64()).unwrap_or(0.0) as i64;
                if let Some(eng) = &mut self.engine {
                    eng.end_ongoing_sound_rpc(id).map_err(|e| e.to_string())?;
                }
                Ok(vec![Json::Bool(true)])
            }
            "print-audicon" => {
                if let Some(eng) = &mut self.engine {
                    eng.print_audicon_rpc();
                }
                Ok(vec![Json::Null])
            }
            "new-word-sound" => {
                // `new-word-sound <word> [onset] [location] [time-in-ms]`
                // (`audio.lisp:901`): a WORD sound whose duration is the
                // speech module's articulation time.
                let word = args.first().map(json_to_text).unwrap_or_default();
                let onset = args.get(1).and_then(|a| a.as_f64()).unwrap_or(0.0);
                let location = args
                    .get(2)
                    .map(json_to_text)
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "EXTERNAL".to_string());
                let in_ms = args
                    .get(3)
                    .map(|a| matches!(a, Json::Bool(true)))
                    .unwrap_or(false);
                let onset_ms = if in_ms {
                    onset as i64
                } else {
                    (onset * 1000.0).round() as i64
                };
                if !word.is_empty() {
                    if let Some(eng) = &mut self.engine {
                        eng.new_word_sound_rpc(word, onset_ms, location);
                    }
                }
                Ok(vec![Json::Null])
            }
            "register-articulation-time" => {
                // `register-articulation-time <string> <time> [time-in-ms]`.
                let word = args.first().map(json_to_text).unwrap_or_default();
                let time = args.get(1).and_then(|a| a.as_f64()).unwrap_or(0.0);
                let in_ms = args
                    .get(2)
                    .map(|a| matches!(a, Json::Bool(true)))
                    .unwrap_or(false);
                let time_ms = if in_ms {
                    time.round() as i64
                } else {
                    (time * 1000.0).round() as i64
                };
                if let Some(eng) = &mut self.engine {
                    eng.register_articulation_time(word.clone(), time_ms);
                }
                Ok(vec![Json::Str(word)])
            }
            "get-articulation-time" => {
                // `get-articulation-time <string> [time-in-ms]`.
                let word = args.first().map(json_to_text).unwrap_or_default();
                let in_ms = args
                    .get(1)
                    .map(|a| matches!(a, Json::Bool(true)))
                    .unwrap_or(false);
                let Some(eng) = &self.engine else {
                    return Ok(vec![Json::Null]);
                };
                let time = eng.get_articulation_time(&word, in_ms);
                Ok(vec![if in_ms {
                    Json::Int(time as i64)
                } else {
                    Json::Float(time)
                }])
            }
            "register-syllable-count" => {
                // `register-syllable-count <word> <syllables>`.
                let word = args.first().map(json_to_text).unwrap_or_default();
                let syllables = args.get(1).and_then(|a| a.as_f64()).unwrap_or(0.0) as i64;
                if word.is_empty() || !(1..=255).contains(&syllables) {
                    return Ok(vec![Json::Null]);
                }
                if let Some(eng) = &self.engine {
                    eng.register_syllable_count(&word, syllables as u8);
                }
                Ok(vec![Json::Str(word)])
            }
            "get-syllable-count" => {
                let word = args.first().map(json_to_text).unwrap_or_default();
                let Some(eng) = &self.engine else {
                    return Ok(vec![Json::Null]);
                };
                Ok(vec![match eng.get_syllable_count(&word) {
                    Some(count) => Json::Int(count as i64),
                    None => Json::Null,
                }])
            }
            "remove-syllable-count" => {
                let word = args.first().map(json_to_text).unwrap_or_default();
                let Some(eng) = &self.engine else {
                    return Ok(vec![Json::Null]);
                };
                Ok(vec![if eng.remove_syllable_count(&word) {
                    Json::Str(word)
                } else {
                    Json::Null
                }])
            }
            "new-digit-sound" => {
                // `new-digit-sound <digit> [onset] [time-in-ms]`.
                let digit = args.first().and_then(|a| a.as_f64()).unwrap_or(0.0) as i64;
                let onset = args.get(1).and_then(|a| a.as_f64()).unwrap_or(0.0);
                let in_ms = args
                    .get(2)
                    .map(|a| matches!(a, Json::Bool(true)))
                    .unwrap_or(false);
                let onset_ms = if in_ms {
                    onset as i64
                } else {
                    (onset * 1000.0).round() as i64
                };
                if let Some(eng) = &mut self.engine {
                    eng.new_digit_sound_rpc(digit, onset_ms);
                }
                Ok(vec![Json::Null])
            }
            "trigger-reward" => {
                let value = args.first().and_then(|a| a.as_f64()).unwrap_or(0.0) as f32;
                if let Some(eng) = &mut self.engine {
                    eng.trigger_reward(value);
                }
                Ok(vec![Json::Null])
            }
            "pbreak" => {
                let names: Vec<String> = args
                    .iter()
                    .filter_map(|a| a.as_str().map(str::to_string))
                    .collect();
                if let Some(eng) = &mut self.engine {
                    eng.pbreak(&names);
                }
                Ok(vec![Json::Null])
            }
            "punbreak" => {
                let names: Vec<String> = args
                    .iter()
                    .filter_map(|a| a.as_str().map(str::to_string))
                    .collect();
                if let Some(eng) = &mut self.engine {
                    eng.punbreak(&names);
                }
                Ok(vec![Json::Null])
            }
            "pdisable" | "penable" => {
                // `pdisable-fct`/`penable-fct` (`procedural-cmds.lisp`): the
                // names come as separate args (`actr.pdisable('p1','p2')`);
                // no args means all productions.
                let names: Vec<String> = args
                    .iter()
                    .filter_map(|a| a.as_str().map(str::to_string))
                    .collect();
                if let Some(eng) = &mut self.engine {
                    if name == "pdisable" {
                        eng.pdisable(&names);
                    } else {
                        eng.penable(&names);
                    }
                }
                Ok(vec![Json::Null])
            }
            "delete-production" => {
                let name = args.first().and_then(|a| a.as_str()).unwrap_or_default();
                if let Some(eng) = &mut self.engine {
                    eng.delete_production(name);
                }
                Ok(vec![Json::Null])
            }
            "p" => {
                // Runtime production definition used by test drivers:
                // `(p name ... ==> ...)`. The flat argument list is rejoined
                // into the Lisp form and parsed by the engine.
                fn text(a: &Json) -> String {
                    match a {
                        Json::Null => "NIL".to_string(),
                        Json::Bool(true) => "T".to_string(),
                        Json::Bool(false) => "NIL".to_string(),
                        Json::Int(i) => i.to_string(),
                        Json::Float(x) => format!("{x}"),
                        Json::Str(s) => s.clone(),
                        Json::Arr(items) => {
                            format!("({})", items.iter().map(text).collect::<Vec<_>>().join(" "))
                        }
                        Json::Obj(_) => "NIL".to_string(),
                    }
                }
                let body: Vec<String> = args.iter().map(text).collect();
                if let Some(eng) = &mut self.engine {
                    let text = format!("(p {})", body.join(" "));
                    eng.define_production_text(&text)
                        .map_err(|e| e.to_string())?;
                }
                Ok(vec![Json::Null])
            }
            "pp" => {
                // `pp` (`procedural-cmds.lisp`): print the named productions'
                // text, or every production when no name is given.
                let names: Vec<String> = args
                    .iter()
                    .filter_map(|a| a.as_str().map(str::to_string))
                    .collect();
                if let Some(eng) = &mut self.engine {
                    eng.print_productions(&names);
                }
                Ok(vec![Json::Null])
            }
            // --- Live experiment window (`devices/virtual/uwi.lisp`) --------
            "open-exp-window" => {
                let title = args
                    .first()
                    .and_then(|a| a.as_str())
                    .unwrap_or("")
                    .to_string();
                let opts = args.get(1);
                let x = opt_i(opts, "x", 300);
                let y = opt_i(opts, "y", 300);
                let width = opt_i(opts, "width", 300);
                let height = opt_i(opts, "height", 300);
                let visible = opt_bool(opts, "visible", true);
                let model = self.current_model.clone().unwrap_or_default();
                // One live experiment window per model; a second open replaces
                // the first. The engine owns the window contents, while the
                // session tracks display metadata and item ids.
                self.close_model_window(&model, remote);
                if let Some(eng) = &mut self.engine {
                    eng.open_window_live(x, y);
                }
                // `open-exp-window` builds a visible-virtual window when a
                // client handler accepts it (`check`), else a headless one.
                if visible {
                    let handlers = self.vwin_check(remote);
                    if !handlers.is_empty() {
                        self.windows.insert(
                            model.clone(),
                            VisWindow {
                                title: title.clone(),
                                x,
                                y,
                                width,
                                height,
                                handlers,
                                items: Vec::new(),
                            },
                        );
                        self.vwin_send_to(
                            &model,
                            &[
                                Json::Str("open".into()),
                                Json::Str(title),
                                Json::Int(x),
                                Json::Int(y),
                                Json::Int(width),
                                Json::Int(height),
                            ],
                            remote,
                        );
                    }
                }
                Ok(vec![Json::Str("window".into())])
            }
            "close-exp-window" => {
                let title = args.first().and_then(|a| a.as_str()).unwrap_or("");
                let model = if title.is_empty() {
                    self.current_model.clone()
                } else {
                    self.window_owner_by_title(title)
                };
                if let Some(model) = model {
                    self.close_model_window(&model, remote);
                }
                Ok(vec![Json::Bool(true)])
            }
            "close-all-exp-windows" => {
                self.close_all_windows(remote);
                Ok(vec![Json::Bool(true)])
            }
            "select-exp-window" => {
                let title = self.vwin_title();
                if let Some(model) = self.current_model.clone() {
                    if !title.is_empty() {
                        self.vwin_send_to(
                            &model,
                            &[Json::Str("select".into()), Json::Str(title)],
                            remote,
                        );
                    }
                }
                Ok(vec![Json::Bool(true)])
            }
            "add-virtual-window-handler" => {
                if let Some(h) = args.first().and_then(|a| a.as_str()) {
                    if !self.vwin_handlers.iter().any(|x| x == h) {
                        self.vwin_handlers.push(h.to_string());
                    }
                }
                Ok(vec![Json::Bool(true)])
            }
            "remove-virtual-window-handler" => {
                if let Some(h) = args.first().and_then(|a| a.as_str()) {
                    self.vwin_handlers.retain(|x| x != h);
                }
                Ok(vec![Json::Bool(true)])
            }
            "visible-virtual-window-mouse-click" => {
                let title = args.first().and_then(|a| a.as_str()).unwrap_or("");
                let x = args.get(1).and_then(|a| a.as_f64()).unwrap_or(0.0) as i64;
                let y = args.get(2).and_then(|a| a.as_f64()).unwrap_or(0.0) as i64;
                // Window-relative â†’ global coordinates (`x-pos`/`y-pos`).
                let owner = self.window_owner_by_title(title);
                let (ox, oy) = owner
                    .as_deref()
                    .and_then(|model| self.window_for(model))
                    .map(|w| (w.x, w.y))
                    .unwrap_or((0, 0));
                let target = owner.or_else(|| self.current_model.clone());
                if let Some(eng) = target.as_deref().and_then(|m| self.engine_mut_for(m)) {
                    eng.click_window(ox + x, oy + y);
                }
                Ok(vec![Json::Null])
            }
            "clear-exp-window" => {
                let model = self.current_model.clone().unwrap_or_default();
                if let Some(eng) = &mut self.engine {
                    eng.clear_window();
                }
                let title = self.vwin_title();
                if let Some(w) = self.window_for(&model).cloned() {
                    for key in &w.items {
                        self.vwin_send_to(
                            &model,
                            &[
                                Json::Str("remove".into()),
                                Json::Str(title.clone()),
                                Json::Str(key.clone()),
                            ],
                            remote,
                        );
                    }
                }
                if let Some(w) = self.current_window_mut() {
                    w.items.clear();
                }
                Ok(vec![Json::Null])
            }
            "create-text-for-exp-window" | "add-text-to-exp-window" => {
                let text = args.get(1).and_then(|a| a.as_str()).unwrap_or("");
                let opts = args.get(2);
                let (x, y) = (opt_i(opts, "x", 0), opt_i(opts, "y", 0));
                let (w, h) = (opt_i(opts, "width", 75), opt_i(opts, "height", 20));
                let font = opt_i(opts, "font-size", 12);
                let color = opt_str(opts, "color", "black");
                let key = self
                    .engine
                    .as_mut()
                    .map(|e| e.create_window_text(text, x, y, w, h, font, &color))
                    .unwrap_or_default();
                if name == "add-text-to-exp-window" && !key.is_empty() {
                    self.add_window_item(&key, remote);
                }
                Ok(vec![Json::Str(key)])
            }
            "create-line-for-exp-window" | "add-line-to-exp-window" => {
                let start = pair(args.get(1));
                let end = pair(args.get(2));
                let color = args.get(3).and_then(|a| a.as_str()).unwrap_or("black");
                let key = self
                    .engine
                    .as_mut()
                    .map(|e| e.create_window_line(start, end, color))
                    .unwrap_or_default();
                if name == "add-line-to-exp-window" && !key.is_empty() {
                    self.add_window_item(&key, remote);
                }
                Ok(vec![Json::Str(key)])
            }
            "create-button-for-exp-window" | "add-button-to-exp-window" => {
                let opts = args.get(1);
                let text = opt_str(opts, "text", "");
                let (x, y) = (opt_i(opts, "x", 0), opt_i(opts, "y", 0));
                let (w, h) = (opt_i(opts, "width", 60), opt_i(opts, "height", 18));
                let color = opt_str(opts, "color", "gray");
                let action = parse_action(option(opts, "action"));
                let key = self
                    .engine
                    .as_mut()
                    .map(|e| e.create_window_button(&text, x, y, w, h, &color, action))
                    .unwrap_or_default();
                if name == "add-button-to-exp-window" && !key.is_empty() {
                    self.add_window_item(&key, remote);
                }
                Ok(vec![Json::Str(key)])
            }
            "create-image-for-exp-window" | "add-image-to-exp-window" => {
                let text = args.get(1).and_then(|a| a.as_str()).unwrap_or("");
                let file = args.get(2).and_then(|a| a.as_str()).unwrap_or("");
                let opts = args.get(3);
                let (x, y) = (opt_i(opts, "x", 0), opt_i(opts, "y", 0));
                let (w, h) = (opt_i(opts, "width", 50), opt_i(opts, "height", 50));
                let clickable = opt_bool(opts, "clickable", true);
                let action = if clickable {
                    parse_action(option(opts, "action"))
                        .or(Some(("IMAGE-WARNING".to_string(), Vec::new())))
                } else {
                    None
                };
                let key = self
                    .engine
                    .as_mut()
                    .map(|e| e.create_window_image(text, file, x, y, w, h, action))
                    .unwrap_or_default();
                if name == "add-image-to-exp-window" && !key.is_empty() {
                    self.add_window_item(&key, remote);
                }
                Ok(vec![Json::Str(key)])
            }
            "add-items-to-exp-window" => {
                let keys: Vec<String> =
                    args[1.min(args.len())..].iter().map(json_to_text).collect();
                let result = self.engine.as_mut().map(|e| e.add_window_items(&keys));
                match result {
                    Some(Ok(defs)) => {
                        for (key, def) in defs {
                            self.send_window_item(&key, def, remote);
                        }
                        Ok(vec![Json::Bool(true)])
                    }
                    Some(Err(err)) => {
                        if let Some(eng) = &mut self.engine {
                            let msg = match err {
                                WindowAddError::InvalidItem => {
                                    "One or more invalid items in call to add-items-to-exp-window.  No items added."
                                }
                                WindowAddError::ExistingItem => {
                                    "One or more existing but invalid items in call to add-items-to-exp-window.  No items added."
                                }
                            };
                            eng.emit_warning_always(msg);
                        }
                        Ok(vec![Json::Null])
                    }
                    None => Ok(vec![Json::Null]),
                }
            }
            "remove-items-from-exp-window" => {
                let keys: Vec<String> =
                    args[1.min(args.len())..].iter().map(json_to_text).collect();
                let model = self.current_model.clone().unwrap_or_default();
                if let Some(eng) = &mut self.engine {
                    eng.remove_window_items(&keys);
                }
                let title = self.vwin_title();
                for key in &keys {
                    self.vwin_send_to(
                        &model,
                        &[
                            Json::Str("remove".into()),
                            Json::Str(title.clone()),
                            Json::Str(key.clone()),
                        ],
                        remote,
                    );
                }
                if let Some(w) = self.current_window_mut() {
                    w.items.retain(|k| !keys.contains(k));
                }
                Ok(vec![Json::Null])
            }
            "modify-text-for-exp-window" => {
                let key = args.first().map(json_to_text).unwrap_or_default();
                let opts = args.get(1);
                let text = option(opts, "text").and_then(|j| j.as_str());
                let x = option(opts, "x").and_then(|j| j.as_f64()).map(|v| v as i64);
                let y = option(opts, "y").and_then(|j| j.as_f64()).map(|v| v as i64);
                let color = option(opts, "color").and_then(|j| j.as_str());
                let font = option(opts, "font-size")
                    .and_then(|j| j.as_f64())
                    .map(|v| v as i64);
                let present = |k: &str| option(opts, k).is_some_and(|j| !matches!(j, Json::Null));
                let changed = ["text", "x", "y", "height", "width", "color", "font-size"]
                    .iter()
                    .any(|k| present(k));
                if let Some(eng) = &mut self.engine {
                    eng.modify_window_text_full(&key, text, x, y, color, font);
                }
                if changed {
                    self.send_window_modify(&key, remote);
                }
                Ok(vec![Json::Null])
            }
            "modify-button-for-exp-window" => {
                let key = args.first().map(json_to_text).unwrap_or_default();
                let opts = args.get(1);
                let text = option(opts, "text").and_then(|j| j.as_str());
                let x = option(opts, "x").and_then(|j| j.as_f64()).map(|v| v as i64);
                let y = option(opts, "y").and_then(|j| j.as_f64()).map(|v| v as i64);
                let width = option(opts, "width")
                    .and_then(|j| j.as_f64())
                    .map(|v| v as i64);
                let height = option(opts, "height")
                    .and_then(|j| j.as_f64())
                    .map(|v| v as i64);
                let color = option(opts, "color").and_then(|j| j.as_str());
                let action = parse_action(option(opts, "action"));
                let present = |k: &str| option(opts, k).is_some_and(|j| !matches!(j, Json::Null));
                let changed = ["text", "x", "y", "height", "width", "color", "action"]
                    .iter()
                    .any(|k| present(k));
                if let Some(eng) = &mut self.engine {
                    eng.modify_window_button_full(&key, text, x, y, width, height, color, action);
                }
                if changed {
                    self.send_window_modify(&key, remote);
                }
                Ok(vec![Json::Null])
            }
            "modify-line-for-exp-window" => {
                let key = args.first().map(json_to_text).unwrap_or_default();
                let start = pair_opt(args.get(1));
                let end = pair_opt(args.get(2));
                let color = args.get(3).and_then(|a| a.as_str());
                let changed = start.is_some() || end.is_some() || color.is_some();
                if let Some(eng) = &mut self.engine {
                    eng.modify_window_line_optional(&key, start, end, color);
                }
                if changed {
                    self.send_window_modify(&key, remote);
                }
                Ok(vec![Json::Null])
            }
            "install-device" => {
                // Any installed device receives speech notifications; the
                // Python tutorial uses this for `output-speech` monitors.
                if let Some(name) = self.current_model.clone() {
                    self.speech_models.insert(name);
                }
                if let Some(eng) = &mut self.engine {
                    eng.install_window();
                    eng.set_speech_device(true);
                }
                Ok(vec![Json::Null])
            }
            "visible-virtuals-available?" => Ok(vec![Json::Bool(!self.vwin_handlers.is_empty())]),
            "start-hand-at-mouse" => {
                if let Some(eng) = &mut self.engine {
                    eng.start_hand_at_mouse();
                }
                Ok(vec![Json::Null])
            }
            "process-events" => Ok(vec![Json::Null]),
            // Window key presses are forwarded by the Environment; the Rust
            // Window key presses are forwarded by the Environment; the Rust
            // task layer has no Lisp output-key handler to invoke, so accept
            // the command (monitors still fire through the command path).
            "output-key" | "output-speech" | "release-key" => Ok(vec![Json::Bool(true)]),
            "correlation" | "mean-deviation" => {
                let a = num_list(args.first());
                let b = num_list(args.get(1));
                let v = if name == "correlation" {
                    correlation(&a, &b)
                } else {
                    mean_deviation(&a, &b)
                };
                // `{output}` defaults to t: `command-output "â€¦: ~6,3F"`.
                let output = !matches!(args.get(2), Some(Json::Null) | Some(Json::Bool(false)));
                if output {
                    let label = if name == "correlation" {
                        "CORRELATION"
                    } else {
                        "MEAN DEVIATION"
                    };
                    if let Some(eng) = &mut self.engine {
                        eng.model_output(&format!("{label}: {v:6.3}"));
                    }
                }
                Ok(vec![Json::Float(v)])
            }
            "whynot" => {
                let names: Vec<String> = args
                    .iter()
                    .filter_map(|a| a.as_str().map(str::to_string))
                    .collect();
                let out = self
                    .engine
                    .as_mut()
                    .map(|e| e.print_whynot(&names))
                    .unwrap_or_default();
                // `whynot-fct` returns the conflict set.
                Ok(vec![Json::Arr(out.into_iter().map(Json::Str).collect())])
            }
            "whynot-dm" => {
                let names: Vec<String> = args
                    .iter()
                    .filter_map(|a| a.as_str().map(str::to_string))
                    .collect();
                if let Some(eng) = &mut self.engine {
                    eng.print_whynot_dm(&names);
                }
                Ok(vec![Json::Null])
            }
            "print-conflict-tree" => {
                if let Some(eng) = &mut self.engine {
                    eng.print_conflict_tree();
                }
                Ok(vec![Json::Null])
            }
            "simulate-retrieval-request" => {
                let forms: Vec<Sexp> = args.iter().map(json_to_sexp).collect();
                let desc = crate::model::parse_chunk_desc(&forms).map_err(|e| e.to_string())?;
                if let Some(eng) = &mut self.engine {
                    eng.simulate_retrieval(&desc).map_err(|e| e.to_string())?;
                }
                Ok(vec![Json::Null])
            }
            "print-chunk-activation-trace" => {
                let name = args
                    .first()
                    .and_then(|a| a.as_str())
                    .ok_or("missing chunk name")?;
                let raw = args.get(1).and_then(|a| a.as_f64()).unwrap_or(0.0);
                let in_ms = !matches!(args.get(2), Some(Json::Bool(false)) | Some(Json::Null));
                let time = if in_ms {
                    raw as i64
                } else {
                    (raw * 1000.0).round() as i64
                };
                if let Some(eng) = &mut self.engine {
                    eng.print_chunk_activation_trace(name, time);
                }
                Ok(vec![Json::Null])
            }
            "print-activation-trace" => {
                let raw = args.first().and_then(|a| a.as_f64()).unwrap_or(0.0);
                let in_ms = !matches!(args.get(1), Some(Json::Bool(false)) | Some(Json::Null));
                let time = if in_ms {
                    raw as i64
                } else {
                    (raw * 1000.0).round() as i64
                };
                if let Some(eng) = &mut self.engine {
                    eng.print_activation_trace(time);
                }
                Ok(vec![Json::Null])
            }
            "print-dm-finsts" => {
                if let Some(eng) = &mut self.engine {
                    eng.print_dm_finsts();
                }
                Ok(vec![Json::Null])
            }
            "saved-activation-history" => {
                let entries = self
                    .engine
                    .as_ref()
                    .map(|eng| eng.saved_activation_history())
                    .unwrap_or_default()
                    .into_iter()
                    .map(|(time, names)| {
                        Json::Arr(vec![
                            Json::Int(time),
                            Json::Arr(names.into_iter().map(Json::Str).collect()),
                        ])
                    })
                    .collect();
                Ok(vec![Json::Arr(entries)])
            }
            "mp-show-queue" => {
                if let Some(eng) = &mut self.engine {
                    eng.print_queue();
                }
                Ok(vec![Json::Null])
            }
            "mp-queue-text" => {
                let Some(eng) = self.engine.as_mut() else {
                    return Ok(vec![Json::Str(String::new())]);
                };
                let mark = eng.out_len();
                eng.print_queue();
                let text = eng.out_text_since(mark);
                eng.truncate_out(mark);
                if self.trace_pos > mark {
                    self.trace_pos = mark;
                }
                Ok(vec![Json::Str(text)])
            }
            // The trace streams are written by the engine already; their
            // monitors are dispatched by `deliver_trace`.
            "model-trace" | "command-trace" | "warning-trace" | "general-trace" => {
                Ok(vec![Json::Null])
            }
            _ => Err(format!("Command {name:?} is not implemented yet.")),
        }
    }

    fn run_cmd(&mut self, name: &str, args: &[Json]) -> Result<Vec<Json>, String> {
        let secs = args.first().and_then(|a| a.as_f64()).unwrap_or(0.0);
        // The Environment's single-step (one event, no terminator).
        if name == "step-once" {
            return self.step_once().map(|b| vec![Json::Bool(b)]);
        }
        let start_ms = (self.time_secs() * 1000.0).round() as i64;
        let mut break_hit = false;
        if self.is_multi() && name == "run" {
            self.run_multi_secs(secs, true, crate::trace::MODULE_WIDTH)?;
        } else {
            let eng = self.engine.as_mut().ok_or("no model loaded")?;
            let r = match name {
                "run" => eng.run_secs(secs),
                "run-full-time" => eng.run_full_time(secs),
                "run-until-time" => eng.run_until(secs),
                "run-n-events" => eng.run_n_events(secs.max(0.0) as u64),
                _ => unreachable!(),
            };
            r.map_err(|e: EngineError| e.to_string())?;
            break_hit = eng.stopped();
        }
        // `run` returns `(values seconds events break)` in ACT-R; the first is
        // the elapsed model time (not the absolute clock), the second the
        // event count (`scheduling.lisp:877`), and the third the break flag.
        let elapsed_ms = (self.time_secs() * 1000.0).round() as i64 - start_ms;
        Ok(vec![
            Json::Float(elapsed_ms as f64 / 1000.0),
            Json::Int(self.run_events() as i64),
            if break_hit {
                Json::Bool(true)
            } else {
                Json::Null
            },
        ])
    }

    fn stepper_id_matches(&self, id: &str) -> bool {
        self.stepper
            .as_ref()
            .is_some_and(|s| s.id.eq_ignore_ascii_case(id))
    }

    fn start_stepper(&mut self, args: &[Json]) -> Result<Vec<Json>, String> {
        if self.stepper.is_some() {
            return Ok(vec![
                Json::Bool(false),
                Json::Str("There is already a stepper open".into()),
            ]);
        }
        let step_all = matches!(args.first(), Some(Json::Bool(true)));
        let tutoring = matches!(args.get(1), Some(Json::Bool(true)));
        let next_cmd = args
            .get(2)
            .and_then(|a| a.as_str())
            .unwrap_or("")
            .to_string();
        let update_cmd = args
            .get(3)
            .and_then(|a| a.as_str())
            .unwrap_or("")
            .to_string();
        if !self.has_command(&next_cmd) {
            return Ok(vec![
                Json::Bool(false),
                Json::Str(format!(
                    "The next-event-fn given {next_cmd:?} did not name a valid command."
                )),
            ]);
        }
        if !self.has_command(&update_cmd) {
            return Ok(vec![
                Json::Bool(false),
                Json::Str(format!(
                    "The update-fn given {update_cmd:?} did not name a valid command."
                )),
            ]);
        }
        if !step_all {
            let trace_on = self
                .engine
                .iter()
                .chain(self.inactive.iter().map(|m| &m.engine))
                .any(|e| e.get_param(":V").as_deref() != Some("NIL"));
            let trace_off = !trace_on;
            if trace_off {
                return Ok(vec![
                    Json::Bool(false),
                    Json::Str("Step-all not enabled and all models have :v set to nil.".into()),
                ]);
            }
        }
        self.symbol_count += 1;
        let id = format!("STEPPER{}", self.symbol_count);
        let shared = Rc::new(RefCell::new(StepperShared {
            step_all,
            tutoring,
            ..StepperShared::default()
        }));
        if let Some(eng) = &mut self.engine {
            eng.set_event_hook(Some(Box::new(StepperHook {
                shared: shared.clone(),
                model: self.current_model.clone().unwrap_or_default(),
            })));
        }
        for model in &mut self.inactive {
            model.engine.set_event_hook(Some(Box::new(StepperHook {
                shared: shared.clone(),
                model: model.name.clone(),
            })));
        }
        self.stepper = Some(Stepper {
            id: id.clone(),
            next_cmd,
            update_cmd,
            shared,
            snapshot: None,
            last_action: String::new(),
        });
        Ok(vec![Json::Bool(true), Json::Str(id)])
    }

    fn stop_stepper(&mut self, args: &[Json]) -> Result<Vec<Json>, String> {
        let id = args.first().and_then(|a| a.as_str()).unwrap_or("");
        if self.stepper_id_matches(id) {
            self.stepper = None;
            if let Some(eng) = &mut self.engine {
                eng.set_event_hook(None);
            }
            for model in &mut self.inactive {
                model.engine.set_event_hook(None);
            }
            Ok(vec![Json::Bool(true)])
        } else {
            Ok(vec![Json::Bool(false)])
        }
    }

    fn step_stepper(&mut self, args: &[Json]) -> Result<Vec<Json>, String> {
        let id = args.first().and_then(|a| a.as_str()).unwrap_or("");
        if !self.stepper_id_matches(id) {
            return Ok(vec![
                Json::Bool(false),
                Json::Str("Invalid id provided to stepper-step".into()),
            ]);
        }
        let stop = matches!(args.get(1), Some(Json::Bool(true)));
        if stop {
            let stepper = self.stepper.as_ref().unwrap();
            let mut s = stepper.shared.borrow_mut();
            s.abort_run = true;
            s.paused = None;
            s.pause_reported = false;
            s.approved = false;
            return Ok(vec![Json::Bool(true), Json::Str(String::new())]);
        }
        let kind = args
            .get(2)
            .and_then(|a| a.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_ascii_lowercase());
        let value = args.get(3);
        let mut skip_type = None;
        let mut skip_value = None;
        let mut skip_time_ms = None;
        if let Some(kind) = &kind {
            match kind.as_str() {
                "production" => {
                    let val = value.and_then(|v| v.as_str()).unwrap_or("");
                    let found = self.engine.as_ref().is_some_and(|e| {
                        e.all_production_names()
                            .iter()
                            .any(|n| n.eq_ignore_ascii_case(val))
                    });
                    if val.is_empty() || !found {
                        return Ok(vec![
                            Json::Bool(false),
                            Json::Str(
                                "Step type Production requires a valid production name.".into(),
                            ),
                        ]);
                    }
                    skip_type = Some("production".to_string());
                    skip_value = Some(val.to_uppercase());
                }
                "time" => {
                    let secs = value.and_then(|v| v.as_f64().or_else(|| v.as_str()?.parse().ok()));
                    let now = self.time_secs();
                    match secs {
                        Some(t) if t > now => {
                            skip_type = Some("time".to_string());
                            skip_time_ms = Some((t * 1000.0).round() as i64);
                        }
                        Some(_) => {
                            return Ok(vec![
                                Json::Bool(false),
                                Json::Str(
                                    "Step type Time given a time that has already occurred.".into(),
                                ),
                            ])
                        }
                        None => {
                            return Ok(vec![
                                Json::Bool(false),
                                Json::Str("Step type Time requires a number in seconds.".into()),
                            ])
                        }
                    }
                }
                "module" => {
                    let val = value.and_then(|v| v.as_str()).unwrap_or("");
                    let found = self.engine.as_ref().is_some_and(|e| {
                        e.module_names().iter().any(|m| m.eq_ignore_ascii_case(val))
                    });
                    if !found {
                        return Ok(vec![
                            Json::Bool(false),
                            Json::Str("Step type Module requires a valid module name.".into()),
                        ]);
                    }
                    skip_type = Some("module".to_string());
                    skip_value = Some(val.to_uppercase());
                }
                other => {
                    return Ok(vec![
                        Json::Bool(false),
                        Json::Str(format!("Step type {other:?} not a valid type.")),
                    ])
                }
            }
        }
        let stepper = self.stepper.as_ref().unwrap();
        let mut s = stepper.shared.borrow_mut();
        let was_paused = s.paused.is_some();
        s.skip_type = skip_type;
        s.skip_value = skip_value;
        s.skip_time_ms = skip_time_ms;
        s.abort_run = false;
        if was_paused {
            s.approved = true;
            s.paused = None;
            s.pause_reported = false;
            s.pending_step_desc = s.pause_desc.take();
        }
        Ok(vec![Json::Bool(true), Json::Str(String::new())])
    }

    fn update_stepper(&mut self, args: &[Json]) -> Result<Vec<Json>, String> {
        let item = args.first().and_then(|a| a.as_str());
        let (snapshot, action, tutoring) = match &self.stepper {
            Some(st) => (
                st.snapshot.clone(),
                st.last_action.clone(),
                st.shared.borrow().tutoring,
            ),
            None => (None, String::new(), false),
        };
        let Some(snapshot) = snapshot else {
            return Ok(if item.is_some() {
                vec![
                    Json::Str(String::new()),
                    Json::Str(String::new()),
                    Json::Str(String::new()),
                    Json::Null,
                ]
            } else {
                vec![Json::Null]
            });
        };
        if let Some(item) = item {
            let Some(d) = snapshot
                .details
                .iter()
                .find(|d| d.name.eq_ignore_ascii_case(item))
            else {
                return Ok(vec![
                    Json::Str(String::new()),
                    Json::Str(String::new()),
                    Json::Str(String::new()),
                    Json::Null,
                ]);
            };
            let production = snapshot
                .labels
                .first()
                .is_some_and(|l| l == "Possible Productions");
            if production {
                let display = if action == "production-selected" || tutoring {
                    d.printed.clone()
                } else {
                    d.instantiation.clone()
                };
                let rows: Vec<Json> = d
                    .binding_details
                    .iter()
                    .map(|(var, val, is_buf)| {
                        Json::Arr(vec![
                            Json::Str(var.clone()),
                            Json::Str(val.clone()),
                            Json::Bool(*is_buf),
                        ])
                    })
                    .collect();
                Ok(vec![
                    Json::Str(d.params.clone()),
                    Json::Str(d.bindings.clone()),
                    Json::Str(display),
                    Json::Arr(rows),
                ])
            } else {
                Ok(vec![
                    Json::Str(d.params.clone()),
                    Json::Str(d.bindings.clone()),
                    Json::Str(d.printed.clone()),
                    Json::Null,
                ])
            }
        } else {
            Ok(vec![snapshot.tutoring])
        }
    }

    fn set_stepper_ready(&mut self, args: &[Json]) -> Result<Vec<Json>, String> {
        let id = args.first().and_then(|a| a.as_str()).unwrap_or("");
        if let Some(st) = &self.stepper {
            if st.id.eq_ignore_ascii_case(id) {
                st.shared.borrow_mut().ready = true;
                return Ok(vec![Json::Bool(true)]);
            }
        }
        Ok(vec![Json::Bool(false)])
    }

    fn set_stepper_tutoring(&mut self, args: &[Json]) -> Result<Vec<Json>, String> {
        let id = args.first().and_then(|a| a.as_str()).unwrap_or("");
        let value = matches!(args.get(1), Some(Json::Bool(true)));
        if let Some(st) = &self.stepper {
            if st.id.eq_ignore_ascii_case(id) {
                st.shared.borrow_mut().tutoring = value;
                return Ok(vec![Json::Bool(true)]);
            }
        }
        Ok(vec![Json::Bool(false)])
    }

    fn set_stepper_step_all(&mut self, args: &[Json]) -> Result<Vec<Json>, String> {
        let id = args.first().and_then(|a| a.as_str()).unwrap_or("");
        let value = matches!(args.get(1), Some(Json::Bool(true)));
        if let Some(st) = &self.stepper {
            if st.id.eq_ignore_ascii_case(id) {
                st.shared.borrow_mut().step_all = value;
                return Ok(vec![Json::Bool(true)]);
            }
        }
        Ok(vec![Json::Bool(false)])
    }

    /// True while a stepper is paused waiting for `step-stepper`.
    pub fn stepper_paused(&self) -> bool {
        self.stepper
            .as_ref()
            .is_some_and(|s| s.shared.borrow().paused.is_some())
    }

    /// Consume the `step-stepper` Stop button's request to abort the run.
    pub fn take_stepper_abort(&self) -> bool {
        match &self.stepper {
            Some(s) => {
                let mut shared = s.shared.borrow_mut();
                let abort = shared.abort_run;
                shared.abort_run = false;
                abort
            }
            None => false,
        }
    }

    /// Return the next-event callback and its formatted event argument once
    /// per paused event.
    pub fn take_stepper_pause(&mut self) -> Option<(String, Option<String>, Vec<Json>)> {
        let (next_cmd, shared) = {
            let st = self.stepper.as_ref()?;
            (st.next_cmd.clone(), st.shared.clone())
        };
        let model = {
            let mut s = shared.borrow_mut();
            if s.paused.is_none() || s.pause_reported {
                return None;
            }
            s.pause_reported = true;
            s.paused_model.clone()
        };
        let (_, description) = self
            .engine_mut_for(model.as_deref().unwrap_or(""))?
            .next_event()?;
        shared.borrow_mut().pause_desc = Some(description.clone());
        Some((next_cmd, model, vec![Json::Str(description)]))
    }

    /// Return the update callback and its seven arguments once the approved
    /// event has executed.
    pub fn take_stepper_update(&mut self) -> Option<(String, Option<String>, Vec<Json>)> {
        let (update_cmd, model, view, description) = {
            let st = self.stepper.as_ref()?;
            let shared = st.shared.clone();
            let mut s = shared.borrow_mut();
            if !s.update_ready {
                return None;
            }
            s.update_ready = false;
            let view = s.stepped.take()?;
            let model = s.stepped_model.clone();
            let description = s.last_step_desc.take().unwrap_or_default();
            (st.update_cmd.clone(), model, view, description)
        };
        let snapshot = self
            .engine_mut_for(model.as_deref().unwrap_or(""))?
            .stepper_snapshot(&view);
        let items = if snapshot.items.is_empty() {
            Json::Null
        } else {
            Json::Arr(snapshot.items.iter().cloned().map(Json::Str).collect())
        };
        let tutorable = snapshot
            .tutorable
            .clone()
            .map(Json::Str)
            .unwrap_or(Json::Null);
        let mut args = vec![Json::Str(description), items, tutorable];
        args.extend(snapshot.labels.iter().cloned().map(Json::Str));
        if let Some(st) = self.stepper.as_mut() {
            st.snapshot = Some(snapshot);
            st.last_action = view.action.clone();
        }
        Some((update_cmd, model, args))
    }

    /// Interleaved-run support for the server: prepare the absolute limit and
    /// the hidden dummy (`run_begin`), then drive the run in slices so a click
    /// can dispatch its client-owned `:action`.
    pub fn run_begin(&mut self, name: &str, secs: f64) -> (i64, bool, bool) {
        if self.is_multi() {
            let limit = self.global_time_ms + (secs * 1000.0).round() as i64;
            let any = self
                .engine
                .as_mut()
                .and_then(|e| e.next_event_key())
                .is_some()
                || self
                    .inactive
                    .iter_mut()
                    .any(|m| m.engine.next_event_key().is_some());
            return (limit, false, any);
        }
        self.engine
            .as_mut()
            .map(|e| e.run_begin(name, secs))
            .unwrap_or((0, false, false))
    }

    /// Whether the active model was explicitly stopped by a break event.
    pub fn is_stopped(&self) -> bool {
        self.engine.as_ref().is_some_and(|engine| engine.stopped())
    }

    /// Whether a model fired a command whose client monitor must run before
    /// the next event.
    pub fn has_pending_fired_commands(&self) -> bool {
        self.engine
            .as_ref()
            .is_some_and(Engine::has_pending_fired_commands)
            || self
                .inactive
                .iter()
                .any(|model| model.engine.has_pending_fired_commands())
    }

    /// Whether a client callback dispatched after a slice queued model work
    /// that is still inside the current run's time limit. Events beyond the
    /// limit stay queued for a later `run` and must not extend this one.
    pub fn has_queued_events_before(&mut self, limit_ms: i64) -> bool {
        self.engine.as_mut().is_some_and(|engine| {
            engine
                .next_event_key()
                .is_some_and(|(time_ms, _, _)| time_ms < limit_ms)
        }) || self.inactive.iter_mut().any(|model| {
            model
                .engine
                .next_event_key()
                .is_some_and(|(time_ms, _, _)| time_ms < limit_ms)
        })
    }

    /// One run slice, reporting why it returned.
    pub fn run_slice_reason(&mut self, limit_ms: i64, full: bool) -> Result<RunStop, String> {
        if self.is_multi() {
            return self.run_multi_slice(limit_ms, None);
        }
        if self.has_pending_module_callbacks() {
            return Ok(RunStop::ModuleCallback);
        }
        if self.has_pending_fired_commands() {
            return Ok(RunStop::FiredCommand);
        }
        if self
            .engine
            .as_ref()
            .is_some_and(Engine::has_pending_device_actions)
        {
            return Ok(RunStop::DeviceAction);
        }
        let device = self
            .engine
            .as_mut()
            .ok_or_else(|| "no model loaded".to_string())?
            .run_slice(limit_ms, full)
            .map_err(|e| e.to_string())?;
        if self
            .engine
            .as_ref()
            .is_some_and(Engine::module_callback_yield)
        {
            return Ok(RunStop::ModuleCallback);
        }
        if self.has_pending_fired_commands() {
            return Ok(RunStop::FiredCommand);
        }
        if device {
            return Ok(RunStop::DeviceAction);
        }
        if self.stepper_paused() {
            return Ok(RunStop::StepperPause);
        }
        let update = self
            .stepper
            .as_ref()
            .is_some_and(|s| s.shared.borrow().update_ready);
        if update {
            Ok(RunStop::StepperUpdate)
        } else {
            Ok(RunStop::Finished)
        }
    }

    /// One capped run slice for the server loop. A single model processes at
    /// most `max_events` events so the connection can service Stop and other
    /// client requests between slices; multi-model already advances one event
    /// per call.
    pub fn run_slice_reason_capped(
        &mut self,
        limit_ms: i64,
        full: bool,
        max_events: u64,
    ) -> Result<RunStop, String> {
        if self.is_multi() {
            return self.run_multi_slice(limit_ms, Some(1));
        }
        if self.has_pending_module_callbacks() {
            return Ok(RunStop::ModuleCallback);
        }
        if self.has_pending_fired_commands() {
            return Ok(RunStop::FiredCommand);
        }
        if self
            .engine
            .as_ref()
            .is_some_and(Engine::has_pending_device_actions)
        {
            return Ok(RunStop::DeviceAction);
        }
        let still = self
            .engine
            .as_mut()
            .ok_or_else(|| "no model loaded".to_string())?
            .run_chunk_yielding(limit_ms, full, Some(max_events), None)
            .map_err(|e| e.to_string())?;
        if self
            .engine
            .as_ref()
            .is_some_and(Engine::module_callback_yield)
        {
            return Ok(RunStop::ModuleCallback);
        }
        if self.has_pending_fired_commands() {
            return Ok(RunStop::FiredCommand);
        }
        if self
            .engine
            .as_ref()
            .is_some_and(Engine::has_pending_device_actions)
        {
            return Ok(RunStop::DeviceAction);
        }
        if self.stepper_paused() {
            return Ok(RunStop::StepperPause);
        }
        if self.stepper_update_ready() {
            return Ok(RunStop::StepperUpdate);
        }
        if still {
            Ok(RunStop::Continue)
        } else {
            Ok(RunStop::Finished)
        }
    }

    fn stepper_update_ready(&self) -> bool {
        self.stepper
            .as_ref()
            .is_some_and(|s| s.shared.borrow().update_ready)
    }

    pub fn stepper_active(&self) -> bool {
        self.stepper.is_some()
    }

    fn run_multi_slice(
        &mut self,
        limit_ms: i64,
        max_events: Option<u64>,
    ) -> Result<RunStop, String> {
        let model_width =
            crate::engine::multi::model_column_width(self.model_order.iter().map(String::len));
        let mut processed = 0u64;
        loop {
            if self.has_pending_module_callbacks() {
                return Ok(RunStop::ModuleCallback);
            }
            let pending_action = self
                .engine
                .as_ref()
                .is_some_and(Engine::has_pending_device_actions)
                || self
                    .inactive
                    .iter()
                    .any(|m| m.engine.has_pending_device_actions());
            if pending_action {
                return Ok(RunStop::DeviceAction);
            }
            if self.stepper_paused() {
                return Ok(RunStop::StepperPause);
            }
            if self.stepper_update_ready() {
                return Ok(RunStop::StepperUpdate);
            }
            let mut best: Option<(i64, i64, u64, usize)> = None;
            let mut beyond_limit = false;
            if let Some((time, priority, seq)) =
                self.engine.as_mut().and_then(|e| e.next_event_key())
            {
                if time > limit_ms {
                    beyond_limit = true;
                } else {
                    best = Some((time, priority, seq, 0));
                }
            }
            for (i, model) in self.inactive.iter_mut().enumerate() {
                if let Some((time, priority, seq)) = model.engine.next_event_key() {
                    if time > limit_ms {
                        beyond_limit = true;
                        continue;
                    }
                    let key = (time, priority, seq, i + 1);
                    if best.map_or(true, |b| {
                        (key.0, std::cmp::Reverse(key.1), key.2)
                            < (b.0, std::cmp::Reverse(b.1), b.2)
                    }) {
                        best = Some(key);
                    }
                }
            }
            let Some((_, _, _, idx)) = best else {
                let stop = if beyond_limit {
                    limit_ms
                } else {
                    self.engine
                        .as_ref()
                        .map(Engine::time_ms)
                        .into_iter()
                        .chain(self.inactive.iter().map(|m| m.engine.time_ms()))
                        .max()
                        .unwrap_or(self.global_time_ms)
                };
                self.global_time_ms = stop;
                for engine in self
                    .engine
                    .iter_mut()
                    .chain(self.inactive.iter_mut().map(|m| &mut m.engine))
                {
                    engine.set_time_ms(stop);
                }
                let reason = if beyond_limit {
                    "Stopped because time limit reached"
                } else {
                    "Stopped because no events left to process"
                };
                let raw =
                    crate::trace::format_line(stop, "------", reason, crate::trace::MODULE_WIDTH);
                self.global_trace
                    .push(crate::engine::multi::with_model_column(
                        &raw,
                        "-",
                        model_width,
                    ));
                self.global_trace_kinds.push(TraceKind::Model);
                self.global_trace_levels.push(Out::Low);
                return Ok(RunStop::Finished);
            };
            let model_name = if idx == 0 {
                self.current_model.clone().unwrap_or_default()
            } else {
                self.inactive[idx - 1].name.clone()
            };
            let (time, lines, kinds, levels, stopped) = if idx == 0 {
                let eng = self.engine.as_mut().ok_or("no model loaded")?;
                let mark = eng.out_len();
                if !eng.run_one_event().map_err(|e| e.to_string())? {
                    return Ok(RunStop::StepperPause);
                }
                (
                    eng.time_ms(),
                    eng.out_since(mark),
                    eng.out_kinds_since(mark),
                    eng.out_levels_since(mark),
                    eng.stopped(),
                )
            } else {
                let eng = &mut self.inactive[idx - 1].engine;
                let mark = eng.out_len();
                if !eng.run_one_event().map_err(|e| e.to_string())? {
                    return Ok(RunStop::StepperPause);
                }
                (
                    eng.time_ms(),
                    eng.out_since(mark),
                    eng.out_kinds_since(mark),
                    eng.out_levels_since(mark),
                    eng.stopped(),
                )
            };
            for (i, line) in lines.into_iter().enumerate() {
                self.global_trace
                    .push(crate::engine::multi::with_model_column(
                        &line,
                        &model_name,
                        model_width,
                    ));
                self.global_trace_kinds
                    .push(kinds.get(i).copied().unwrap_or(TraceKind::Model));
                self.global_trace_levels
                    .push(levels.get(i).copied().unwrap_or(Out::Low));
            }
            self.global_time_ms = self.global_time_ms.max(time);
            self.global_run_events += 1;
            let module_pending = if idx == 0 {
                self.engine
                    .as_ref()
                    .is_some_and(Engine::has_pending_module_callbacks)
            } else {
                self.inactive
                    .get(idx - 1)
                    .is_some_and(|model| model.engine.has_pending_module_callbacks())
            };
            if module_pending {
                return Ok(RunStop::ModuleCallback);
            }
            if stopped {
                // A break event is global to the meta-process: stop every
                // model and emit the `run` terminator once.
                let stop = self.global_time_ms;
                let raw = crate::trace::format_line(
                    stop,
                    "------",
                    "Stopped because break event",
                    crate::trace::MODULE_WIDTH,
                );
                self.global_trace
                    .push(crate::engine::multi::with_model_column(
                        &raw,
                        "-",
                        model_width,
                    ));
                self.global_trace_kinds.push(TraceKind::Model);
                self.global_trace_levels.push(Out::Low);
                for engine in self
                    .engine
                    .iter_mut()
                    .chain(self.inactive.iter_mut().map(|m| &mut m.engine))
                {
                    engine.set_time_ms(stop);
                }
                return Ok(RunStop::Finished);
            }
            processed += 1;
            if max_events.is_some_and(|n| processed >= n) {
                return Ok(RunStop::Continue);
            }
        }
    }

    /// One run slice; `true` when it yielded for a pending device action.
    pub fn run_slice(&mut self, limit_ms: i64, full: bool) -> Result<bool, String> {
        Ok(matches!(
            self.run_slice_reason(limit_ms, full)?,
            RunStop::DeviceAction
        ))
    }

    /// One chunk of an interactive run (Environment): process toward
    /// `limit_ms`, capped by `max_events`/`soft_ms`, returning whether the run
    /// is still going. See [`Engine::run_chunk`].
    pub fn run_chunk(
        &mut self,
        limit_ms: i64,
        full: bool,
        max_events: Option<u64>,
        soft_ms: Option<i64>,
    ) -> Result<bool, String> {
        self.engine
            .as_mut()
            .ok_or_else(|| "no model loaded".to_string())?
            .run_chunk(limit_ms, full, max_events, soft_ms)
            .map_err(|e| e.to_string())
    }

    /// The Environment's single-step: execute one event (no stop terminator).
    pub fn step_once(&mut self) -> Result<bool, String> {
        self.engine
            .as_mut()
            .map(|e| e.step_once().map_err(|err| err.to_string()))
            .unwrap_or(Ok(false))
    }

    /// Drain the selected model's device actions, for the Python bridge.
    pub fn take_pending_device_actions(&mut self) -> Vec<(String, Vec<Json>)> {
        self.engine
            .as_mut()
            .map(|e| e.take_pending_device_actions())
            .unwrap_or_default()
    }

    /// Drain device actions from every model, tagging each with its owner.
    pub fn take_pending_device_actions_with_models(
        &mut self,
    ) -> Vec<(Option<String>, String, Vec<Json>)> {
        let mut actions = Vec::new();
        if let Some(engine) = &mut self.engine {
            let model = self.current_model.clone();
            for (command, args) in engine.take_pending_device_actions() {
                actions.push((model.clone(), command, args));
            }
        }
        for model in &mut self.inactive {
            for (command, args) in model.engine.take_pending_device_actions() {
                actions.push((Some(model.name.clone()), command, args));
            }
        }
        actions
    }

    /// Whether any model queued a deferred module callback.
    pub fn has_pending_module_callbacks(&self) -> bool {
        self.engine
            .as_ref()
            .is_some_and(Engine::has_pending_module_callbacks)
            || self
                .inactive
                .iter()
                .any(|model| model.engine.has_pending_module_callbacks())
    }

    /// Drain deferred module callbacks from every model, with the owning
    /// connection, model name, callback command, and JSON arguments.
    pub fn take_pending_module_callbacks_with_models(
        &mut self,
    ) -> Vec<(Option<String>, String, String, Vec<Json>)> {
        let mut callbacks = Vec::new();
        if let Some(engine) = &mut self.engine {
            for callback in engine.take_pending_module_callbacks() {
                let args = callback
                    .args
                    .iter()
                    .map(remote_module::value_to_json)
                    .collect();
                callbacks.push((callback.connection, callback.model, callback.command, args));
            }
        }
        for model in &mut self.inactive {
            for callback in model.engine.take_pending_module_callbacks() {
                let args = callback
                    .args
                    .iter()
                    .map(remote_module::value_to_json)
                    .collect();
                callbacks.push((callback.connection, callback.model, callback.command, args));
            }
        }
        callbacks
    }

    /// The model time in seconds, for `run`'s first return value.
    pub fn time_secs(&self) -> f64 {
        if self.is_multi() {
            self.global_time_ms as f64 / 1000.0
        } else {
            self.engine.as_ref().map(|e| e.time_secs()).unwrap_or(0.0)
        }
    }

    /// Events evaluated in the last `run`, for its second return value.
    pub fn run_events(&self) -> u64 {
        if self.is_multi() {
            self.global_run_events
        } else {
            self.engine.as_ref().map(|e| e.run_events()).unwrap_or(0)
        }
    }

    /// Whether the last run stopped on a break event.
    pub fn run_break_hit(&self) -> bool {
        self.engine.as_ref().is_some_and(|e| e.stopped())
    }

    /// Load model definitions from in-memory Lisp source.
    ///
    /// This is the embedder entry point: a Python builder renders a
    /// `define-model` source and hands it here instead of writing a file.
    /// Task-file `defun`s are not parsed; Python callbacks are registered
    /// through [`Session::add_remote`] and the fired-command bridge.
    pub fn load_source(&mut self, source: &str) -> Result<(), String> {
        self.user_fns.extend(model::parse_defuns(source));
        self.user_vars.extend(model::parse_task_globals(source));
        for (cmd, fname) in model::parse_commands(source) {
            if let Some(def) = self.user_fns.get(&fname).cloned() {
                self.user_fns.insert(cmd, def);
            }
        }
        let modules = self.module_set();
        let loaded = crate::model::load_models_from_str_with_modules(source, &modules)
            .map_err(|e| e.to_string())?;
        self.prepare_model_load();
        let mut remote = NullRemote;
        for def in loaded {
            self.add_model_definition(def, None, &mut remote, false)?;
        }
        self.model_files.push("<source>".to_string());
        Ok(())
    }

    /// Load a model or task file from a filesystem path.  ACT-R logical names
    /// (`ACT-R:tutorial;unit1;count.lisp`) are deliberately unsupported.
    fn load(&mut self, path: &str, remote: &mut dyn Remote) -> Result<(), String> {
        // ACT-R's `load` evaluates top-level forms, so a file that starts with
        // `(clear-all)` replaces the loaded models.  `load-act-r-model` and
        // `load-act-r-code` both go through Lisp `load` (`dispatcher.lisp`).
        let clears_all = filesystem_path(path)
            .ok()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map(|src| model::source_clears_all(&src))
            .unwrap_or(false);
        if clears_all {
            self.evaluate("clear-all", None, &[], remote)?;
        }
        self.load_file(path, remote, true).map(|_| ())
    }

    /// Load a file and optionally dispatch its `creating-model` signal. Reload
    /// suppresses the immediate signal so it can emit delete/create in order.
    fn load_file(
        &mut self,
        path: &str,
        remote: &mut dyn Remote,
        notify: bool,
    ) -> Result<Vec<String>, String> {
        let path = filesystem_path(path)?;
        if !path.is_file() {
            return Err(format!("no such file: {}", path.display()));
        }
        let mut created = Vec::new();
        let source = std::fs::read_to_string(&path).ok();
        if let Some(src) = &source {
            self.user_fns.extend(model::parse_defuns(src));
            self.user_vars.extend(model::parse_task_globals(src));
            for (cmd, fname) in model::parse_commands(src) {
                if let Some(def) = self.user_fns.get(&fname).cloned() {
                    self.user_fns.insert(cmd, def);
                }
            }
        }
        if !crate::file_defines_model(&path)? {
            // SBCL's `load` evaluates ordinary top-level forms, so a code
            // sidecar can use the existing `(delete-model name)` form even
            // though it is not a remote command.
            if let Some(src) = &source {
                for target in model::parse_model_deletions(src) {
                    let name = target.or_else(|| self.current_model.clone());
                    let Some(name) = name else {
                        continue;
                    };
                    self.queue_signal("deleting-model", vec![Json::Str(name.clone())]);
                    self.close_model_window(&name, remote);
                    self.remove_model(&name);
                }
            }
        }
        if crate::file_defines_model(&path)? {
            self.prepare_model_load();
            let modules = self.module_set();
            let loaded =
                model::load_models_with_modules(&path, &modules).map_err(|e| e.to_string())?;
            for def in loaded {
                let name = def.name.clone();
                self.close_model_window(&name, remote);
                created.push(name);
                self.add_model_definition(
                    def,
                    Some(path.to_string_lossy().into_owned()),
                    remote,
                    true,
                )?;
            }
            self.last_model_file = Some(path.to_string_lossy().into_owned());
        }
        self.model_files.push(path.to_string_lossy().into_owned());
        // `add-new-model` dispatches `creating-model` so the Environment's
        // model menu updates (`meta-process.lisp:426`).
        if notify {
            for name in &created {
                let _ = self.evaluate(
                    "creating-model",
                    Some(name),
                    &[Json::Str(name.clone())],
                    remote,
                );
            }
        }
        Ok(created)
    }

    /// `set-system-parameter-value` (`central-parameters.lisp:131`). Only
    /// `:starting-parameters` matters here: its `:testing-function` is a remote
    /// command the client owns (invoked through the callback path), and the
    /// other entries are re-applied to the engine.
    pub fn set_system_param(&mut self, key: &str, val: Json) {
        if matches!(val, Json::Null) {
            self.system_params.remove(key);
            return;
        }
        self.system_params.insert(key.to_string(), val.clone());
        if key == ":STARTING-PARAMETERS" {
            // Route the whole list through the engine's own handler instead of
            // applying each pair here. Only that path records the entries in
            // `starting_params`, which is what makes `reset` re-apply them
            // (`central-parameters.lisp:131`). Applying them pair-by-pair set
            // e.g. `:seed` once at load and then lost it at every reset â€”
            // `paired-learning` needs the seed re-applied at the task boundary
            // so its RNG stream restarts where ACT-R's does.
            //
            // `:testing-function` names a client-owned command; `apply_sgp` has
            // no arm for it, so it is stored and re-applied as a no-op (the
            // reset hook invokes it separately, PORTING-NOTES #219).
            if let Some(eng) = &mut self.engine {
                let sexp = json_to_sexp(&val);
                let _ = eng.apply_sgp(":starting-parameters", &sexp);
            }
        }
    }

    /// `:starting-parameters` replayed from a spec's `(:SGP :STARTING-PARAMETERS
    /// â€¦)` step. Routing it through the session (rather than straight to the
    /// engine) is what lets the reset hook see its `:testing-function`.
    pub fn set_starting_params(&mut self, val: &Sexp) {
        self.set_system_param(":STARTING-PARAMETERS", sexp_to_json(val));
    }

    /// Reset the model and run the `:testing-function` hook â€” the path the RPC
    /// `reset` command takes (`invoke_testing_fn`). The test harness replays a
    /// spec's `(:RESET)` through this rather than the engine directly, or a spec
    /// whose runs depend on the hook (the fan stubs' `trace-fan-run`, which sets
    /// `:act t`) silently loses the trace it enables.
    pub fn reset_model(&mut self) -> Result<(), String> {
        if let Some(eng) = &mut self.engine {
            eng.reset().map_err(|e| e.to_string())?;
        }
        struct NoRemote;
        impl Remote for NoRemote {
            fn call(
                &mut self,
                _n: &str,
                _m: Option<&str>,
                _a: Vec<Json>,
            ) -> Result<Vec<Json>, String> {
                Err("no remote client".into())
            }
        }
        self.invoke_testing_fn(&mut NoRemote);
        Ok(())
    }

    /// The `:testing-function` from `:starting-parameters`, quotes stripped
    /// (`"'python-set-testing-traces'"` â†’ `python-set-testing-traces`).
    fn testing_fn(&self) -> Option<String> {
        let items = match self.system_params.get(":STARTING-PARAMETERS") {
            Some(Json::Arr(a)) => a,
            _ => return None,
        };
        let mut i = 0;
        while i + 1 < items.len() {
            let is_fn = items[i]
                .as_str()
                .map(|k| k.eq_ignore_ascii_case(":testing-function"))
                .unwrap_or(false);
            if is_fn {
                let n = items[i + 1].as_str().unwrap_or("").trim_matches('\'');
                if !n.is_empty() {
                    return Some(n.to_string());
                }
            }
            i += 2;
        }
        None
    }

    /// The client-owned `:testing-function` a `reset` deferred, if any.
    pub fn take_pending_testing_fn(&mut self) -> Option<String> {
        self.pending_testing_fn.take()
    }

    /// Signals a command generated for the server to deliver after it has
    /// released the session borrow.
    pub fn take_pending_signals(&mut self) -> Vec<(String, Option<String>, Vec<Json>)> {
        std::mem::take(&mut self.pending_signals)
    }

    fn queue_signal(&mut self, name: &str, args: Vec<Json>) {
        self.pending_signals
            .push((name.to_string(), self.current_model.clone(), args));
    }

    /// `(call-testing-module-function)` (`model-tester.cl:485`): ACT-R's
    /// `:testing-module` reset hook. Dispatches the named client command, or
    /// applies the well-known `set-testing-traces` effect.
    fn invoke_testing_fn(&mut self, remote: &mut dyn Remote) {
        let Some(name) = self.testing_fn() else {
            return;
        };
        if let Some(c) = self.commands.get(&name).cloned() {
            if matches!(c.owner, Owner::Remote { .. }) {
                // A client-owned command. ACT-R fires this hook from inside
                // `reset`, but `remote.call` holds `&mut Session` across the
                // callback, so a testing function that calls back in (e.g.
                // `set-parameter-value`, as `paired-learning`'s does) would
                // block forever: its nested request arrives while the session
                // is borrowed and cannot be dispatched. Hand it to the
                // connection layer instead, which runs it with the borrow
                // released and services nested requests reentrantly.
                self.pending_testing_fn = Some(name);
                return;
            }
            let _ = self.underlying(&c, &name, None, &[], remote);
            return;
        }
        // `set-testing-traces` (`model-tester.cl:494`): `(sgp :v t :cmdt t)`.
        if name.to_uppercase().contains("TESTING-TRACES") {
            if let Some(eng) = &mut self.engine {
                let _ = eng.apply_sgp(":v", &Sexp::Sym("T".into()));
                let _ = eng.apply_sgp(":cmdt", &Sexp::Sym("T".into()));
            }
            return;
        }
        // The tutorial fan stubs' testing functions
        // (`test-models/fan-no-pm.lisp:3`, `fan.lisp:9`):
        // `trace-fan-run` = `(set-testing-traces)` + `(sgp :act t)`, which is why
        // every run it covers shows the declarative activation trace.
        if name.eq_ignore_ascii_case("trace-fan-run") {
            if let Some(eng) = &mut self.engine {
                let _ = eng.apply_sgp(":v", &Sexp::Sym("T".into()));
                let _ = eng.apply_sgp(":cmdt", &Sexp::Sym("T".into()));
                let _ = eng.apply_sgp(":act", &Sexp::Sym("T".into()));
            }
        }
        // `break-fan-run` (`test-models/fan.lisp:4`): testing traces plus a
        // breakpoint on ENCODE-PERSON, which prints the instantiation and stops
        // the run so the caller can dump the retrieval buffer.
        if name.eq_ignore_ascii_case("break-fan-run") {
            if let Some(eng) = &mut self.engine {
                let _ = eng.apply_sgp(":v", &Sexp::Sym("T".into()));
                let _ = eng.apply_sgp(":cmdt", &Sexp::Sym("T".into()));
                eng.pbreak(&["ENCODE-PERSON".to_string()]);
            }
        }
    }

    /// `schedule-event[-relative|-now]`: `(time, action, options)` (or
    /// `(action, options)` for `-now`). The `:params` option becomes the
    /// command's arguments.
    fn next_event_id(&mut self) -> i64 {
        self.next_event_id += 1;
        self.next_event_id
    }

    fn schedule_event_cmd(&mut self, kind: &str, args: &[Json]) -> Option<i64> {
        let now = self.engine.as_ref().map(|e| e.time_ms()).unwrap_or(0);
        let (at_ms, action, options) = match kind {
            "schedule-event-now" => (now, args.first(), args.get(1)),
            _ => {
                let t = args.first().and_then(|a| a.as_f64()).unwrap_or(0.0);
                let options = args.get(2);
                let time_in_ms = option(options, "time-in-ms")
                    .map(|value| !matches!(value, Json::Bool(false) | Json::Null))
                    .unwrap_or(false);
                let ms = if time_in_ms {
                    t.round() as i64
                } else {
                    (t * 1000.0).round() as i64
                };
                let at = if kind == "schedule-event-relative" {
                    now + ms
                } else {
                    ms
                };
                (at, args.get(1), options)
            }
        };
        let Some(action) = action.and_then(|a| a.as_str()) else {
            return None;
        };
        let mut sexps: Vec<Sexp> = match options {
            // The Python client sends `[[key, value], ...]`; select `:params`.
            Some(Json::Arr(a))
                if a.iter().any(|option| {
                    matches!(option, Json::Arr(pair) if pair.first().is_some_and(|key| key.as_str().is_some()))
                }) =>
            {
                match option(options, "params") {
                    Some(Json::Arr(params)) => params.iter().map(json_to_sexp).collect(),
                    _ => Vec::new(),
                }
            }
            // The test-step command form has no JSON object type, so a flat
            // third argument is its parameter list.
            Some(Json::Arr(a)) => a.iter().map(json_to_sexp).collect(),
            Some(Json::Obj(items)) => match items.iter().find(|(k, _)| k == "params") {
                Some((_, Json::Arr(a))) => a.iter().map(json_to_sexp).collect(),
                _ => Vec::new(),
            },
            _ => Vec::new(),
        };
        let id = self.next_event_id();
        let remote_action = self.command_is_remote(action);
        // A scheduled event with a destination prepends the module instance.
        // For an external module the instance is the creation callback's
        // return value; the vendored declarative example returns the model
        // name, so that is what its `retrieved-chunk` callback expects.
        let has_destination = option(options, "destination")
            .is_some_and(|value| !matches!(value, Json::Null | Json::Bool(false)));
        if remote_action && has_destination {
            if let Some(model) = self.current_model.clone() {
                sexps.insert(0, Sexp::Sym(model.to_uppercase()));
            }
        }
        let output = option(options, "output")
            .map(|value| !matches!(value, Json::Null | Json::Bool(false)))
            .unwrap_or(true);
        if let Some(eng) = &mut self.engine {
            if remote_action {
                eng.register_task_command(action);
            }
            eng.schedule_command_rpc(at_ms, action, &sexps, Some(id), output);
            Some(id)
        } else {
            None
        }
    }

    /// (Re)build the engine from the loaded models.
    /// Rebuild the engine after an in-place definition change (`chunk-type`,
    /// `add-dm`, â€¦).
    ///
    /// A fresh engine's construction reset arms device run 0, so a device
    /// task's script for the run in progress would be dropped and the run
    /// would end with no window at all (`bst`'s `build-display`). Carry the
    /// run position across, and re-arm that run.
    fn rebuild_engine_in_place(&mut self) -> Result<(), String> {
        let run = self.engine.as_ref().map(|e| e.device_run()).unwrap_or(0);
        // The rebuild is for a definition change, not a new model: ACT-R's
        // `chunk-type` does not clear the trace, and a fresh engine starts with
        // an empty one. Losing it wiped every earlier trial's output whenever a
        // spec interleaves a rebuild with its runs (`bst`'s per-trial
        // `chunk-type`), leaving only the last trial in the compared trace.
        let trace = self
            .engine
            .as_ref()
            .map(|e| e.out_since(0))
            .unwrap_or_default();
        // `build_engine` also resets the global trace buffer. A runtime
        // definition change (the relay's `define-chunks`, a task's
        // `chunk-type`) must not replay or reorder the trace already
        // delivered this run.
        let global_trace = std::mem::take(&mut self.global_trace);
        let global_kinds = std::mem::take(&mut self.global_trace_kinds);
        let global_levels = std::mem::take(&mut self.global_trace_levels);
        let global_pos = self.global_trace_pos;
        let trace_pos = self.trace_pos;
        let result = self.build_engine();
        self.global_trace = global_trace;
        self.global_trace_kinds = global_kinds;
        self.global_trace_levels = global_levels;
        self.global_trace_pos = global_pos;
        self.trace_pos = trace_pos;
        result?;
        if let Some(eng) = self.engine.as_mut() {
            eng.set_device_run(run);
            eng.set_out_lines(trace);
        }
        Ok(())
    }

    /// `schedule-break[-relative]`: enqueue `Event::Break`. The Tcl
    /// Environment's Stop button sends `schedule-break-relative 0`; other
    /// callers may pass `:priority :min` and details.
    fn schedule_break_cmd(&mut self, relative: bool, args: &[Json]) {
        let Some(time) = args.first().and_then(|a| {
            a.as_f64()
                .or_else(|| a.as_str().and_then(|s| s.parse::<f64>().ok()))
        }) else {
            return;
        };
        let priority_min = args.iter().any(|a| {
            a.as_str()
                .is_some_and(|s| s.eq_ignore_ascii_case(":min") || s.eq_ignore_ascii_case("min"))
        });
        let details = args
            .iter()
            .skip(1)
            .filter_map(|a| a.as_str())
            .find(|s| {
                !s.starts_with(':')
                    && !s.eq_ignore_ascii_case("min")
                    && !s.eq_ignore_ascii_case("max")
            })
            .unwrap_or("")
            .to_string();
        let now_ms = (self.time_secs() * 1000.0).round() as i64;
        let target_ms = if relative {
            now_ms + (time * 1000.0).round() as i64
        } else {
            (time * 1000.0).round() as i64
        };
        let delay_ms = (target_ms - now_ms).max(0);
        if let Some(eng) = &mut self.engine {
            eng.schedule_break_relative(delay_ms, priority_min, details);
        }
    }

    fn build_engine(&mut self) -> Result<(), String> {
        let def = if let Some(name) = self.current_model.as_deref() {
            self.defs
                .iter()
                .find(|d| d.name.eq_ignore_ascii_case(name))
                .cloned()
        } else {
            self.defs.last().cloned()
        };
        let Some(def) = def else {
            return Ok(());
        };
        self.current_model = Some(def.name.clone());
        let eng = self.make_engine(&def, false)?;
        self.engine = Some(eng);
        self.rebuild_global_trace();
        self.trace_pos = 0;
        // `set-system-parameter-value` settings are global in ACT-R and
        // survive a model (re)load â€” `:starting-parameters` is re-applied by
        // the central-parameters reset hook (`central-parameters.lisp:131`).
        // The engine is rebuilt from scratch here, so replay them, or a
        // `load_act_r_model` after `set-system-parameter-value` would silently
        // drop e.g. the `:seed` and fall back to the model body's.
        let params: Vec<(String, Json)> = self
            .system_params
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        for (k, v) in params {
            self.set_system_param(&k, v);
        }
        Ok(())
    }
}

/// The monitor kind a `monitor` request installs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MonitorWhen {
    Before,
    After,
    Simple,
}

/// The trace stream a command's own output belongs to.
fn command_trace_kind(name: &str) -> TraceKind {
    match name {
        "run" | "run-full-time" | "run-until-time" | "run-n-events" | "step-once" | "reset"
        | "reload" | "load-act-r-model" | "load-act-r-code" | "clear-all" => TraceKind::Model,
        "print-warning" => TraceKind::Warning,
        "act-r-output" => TraceKind::General,
        "model-output" => TraceKind::Model,
        _ => TraceKind::Command,
    }
}

/// Runtime model paths are filesystem paths.  ACT-R's logical names are a
/// fixture/tooling concern, not part of the Rust runtime.
fn filesystem_path(path: &str) -> Result<PathBuf, String> {
    let trimmed = path.trim_start();
    if trimmed.to_ascii_uppercase().starts_with("ACT-R:") || trimmed.contains(';') {
        return Err(format!(
            "ACT-R logical paths are not supported: {path:?}; pass a filesystem path"
        ));
    }
    Ok(PathBuf::from(path))
}

/// JSON â†’ the engine's `Sexp`. Strings become symbols (the Python client
/// sends names/values as strings, which ACT-R `decode-string`s).
pub fn json_to_sexp(j: &Json) -> Sexp {
    match j {
        Json::Null => Sexp::Sym("NIL".into()),
        Json::Bool(true) => Sexp::Sym("T".into()),
        Json::Bool(false) => Sexp::Sym("NIL".into()),
        Json::Int(i) => Sexp::Int(*i),
        Json::Float(x) => Sexp::Float(*x),
        Json::Str(s) => Sexp::Sym(s.to_uppercase()),
        Json::Arr(items) => Sexp::List(items.iter().map(json_to_sexp).collect()),
        // The spec harness wraps a *string* argument in `{"str": â€¦}` because
        // JSON cannot distinguish a Lisp string from a symbol name, and the
        // generic command path would otherwise turn `"changed"` into `CHANGED`.
        Json::Obj(o) => match o.iter().find(|(k, _)| k == "str") {
            Some((_, Json::Str(s))) => Sexp::Str(s.clone()),
            _ => Sexp::Sym("NIL".into()),
        },
    }
}

/// The engine's `Sexp` â†’ JSON, the inverse of [`json_to_sexp`], for replaying a
/// recorded command step's arguments through [`Session::evaluate`]. `NIL`/`T`
/// become `null`/`true`; other symbols and strings become JSON strings (what
/// the client sends for names).
pub fn sexp_to_json(s: &Sexp) -> Json {
    match s {
        Sexp::Int(i) => Json::Int(*i),
        Sexp::Float(x) => Json::Float(*x),
        Sexp::Str(t) => Json::Str(t.clone()),
        Sexp::Sym(name) => {
            if name == "NIL" {
                Json::Null
            } else if name == "T" {
                Json::Bool(true)
            } else {
                Json::Str(name.clone())
            }
        }
        Sexp::List(items) => Json::Arr(items.iter().map(sexp_to_json).collect()),
    }
}

/// Look up an option in the `[["key",value], â€¦]` list the Python client
/// passes to `schedule-event-*` (`actr.py:924`).
fn option<'a>(options: Option<&'a Json>, key: &str) -> Option<&'a Json> {
    let arr = match options {
        Some(Json::Arr(a)) => a,
        _ => return None,
    };
    for pair in arr {
        if let Json::Arr(p) = pair {
            let matches = p
                .first()
                .and_then(|k| k.as_str())
                .map(|k| k.eq_ignore_ascii_case(key))
                .unwrap_or(false);
            if matches {
                return p.get(1);
            }
        }
    }
    None
}

/// An integer option from an `[["key",value], â€¦]` list.
fn opt_i(options: Option<&Json>, key: &str, default: i64) -> i64 {
    option(options, key)
        .and_then(|j| j.as_f64())
        .map(|v| v.round() as i64)
        .unwrap_or(default)
}

/// `add-button-to-exp-window`'s `:action`: a command name, or a list whose
/// head is the command and whose tail is its arguments
/// (`("bst-button-pressed" 15 "under")`).
fn parse_action(a: Option<&Json>) -> Option<(String, Vec<Json>)> {
    match a? {
        Json::Str(s) => Some((s.clone(), Vec::new())),
        Json::Arr(items) => {
            let name = items.first().and_then(|j| j.as_str())?.to_string();
            Some((name, items[1..].to_vec()))
        }
        _ => None,
    }
}

/// A string option from an `[["key",value], â€¦]` list.
/// A boolean option (`:visible`): absent â†’ `default`; `nil`/`false` â†’ false.
fn opt_bool(options: Option<&Json>, key: &str, default: bool) -> bool {
    match option(options, key) {
        None => default,
        Some(Json::Bool(b)) => *b,
        Some(Json::Null) => false,
        Some(Json::Str(s)) => !s.eq_ignore_ascii_case("nil") && !s.eq_ignore_ascii_case("false"),
        Some(Json::Int(i)) => *i != 0,
        Some(_) => true,
    }
}

fn opt_str(options: Option<&Json>, key: &str, default: &str) -> String {
    option(options, key)
        .and_then(|j| j.as_str())
        .map(str::to_string)
        .unwrap_or_else(|| default.to_string())
}

/// The visible-window op for one item (`process_env_window`, Tcl window
/// handler). Shared by add and modify callbacks.
fn window_item_op(title: &str, key: &str, def: WindowItemDef) -> Vec<Json> {
    match def {
        WindowItemDef::Text(d) => vec![
            Json::Str("text".into()),
            Json::Str(title.to_string()),
            Json::Str(key.to_string()),
            Json::Int(d.x),
            Json::Int(d.y),
            Json::Str(d.text),
            Json::Str(d.color),
            Json::Int(d.font_size),
        ],
        WindowItemDef::Button(d) => vec![
            Json::Str("button".into()),
            Json::Str(title.to_string()),
            Json::Str(key.to_string()),
            Json::Int(d.x),
            Json::Int(d.y),
            Json::Int(d.width),
            Json::Int(d.height),
            Json::Str(d.text),
            Json::Str(d.color),
        ],
        WindowItemDef::Line(d) => vec![
            Json::Str("line".into()),
            Json::Str(title.to_string()),
            Json::Str(key.to_string()),
            Json::Int(d.start.0),
            Json::Int(d.start.1),
            Json::Int(d.end.0),
            Json::Int(d.end.1),
            Json::Str(d.color),
        ],
        WindowItemDef::Image(d) => vec![
            Json::Str("image".into()),
            Json::Str(title.to_string()),
            Json::Str(key.to_string()),
            Json::Int(d.x),
            Json::Int(d.y),
            Json::Str(d.file),
            Json::Int(d.width),
            Json::Int(d.height),
        ],
    }
}
/// An optional `[x, y]` pair: `nil`/absent leaves the endpoint unchanged.
fn pair_opt(j: Option<&Json>) -> Option<(i64, i64)> {
    let Json::Arr(a) = j? else {
        return None;
    };
    Some((
        a.first().and_then(|x| x.as_f64())? as i64,
        a.get(1).and_then(|x| x.as_f64())? as i64,
    ))
}
/// A `[x, y]` pair (a line endpoint).
fn pair(j: Option<&Json>) -> (i64, i64) {
    match j {
        Some(Json::Arr(a)) => (
            a.first().and_then(|x| x.as_f64()).unwrap_or(0.0) as i64,
            a.get(1).and_then(|x| x.as_f64()).unwrap_or(0.0) as i64,
        ),
        _ => (0, 0),
    }
}

/// JSON â†’ display text (for `model-output`/`print-warning`).
/// The Lisp dispatcher passes a command's argument list as one nested list:
/// `params: ["handler", model, ["open", title, ...]]`. The Rust dispatcher
/// sends the same op flat, so accept both shapes.
pub(crate) fn window_op(args: &[Json]) -> Vec<Json> {
    match args {
        [Json::Arr(op)] => op.clone(),
        _ => args.to_vec(),
    }
}

pub fn json_to_text(j: &Json) -> String {
    match j {
        Json::Null => String::new(),
        Json::Bool(true) => "T".into(),
        Json::Bool(false) => "NIL".into(),
        Json::Int(i) => i.to_string(),
        Json::Float(x) => x.to_string(),
        Json::Str(s) => s.clone(),
        Json::Arr(items) => items.iter().map(json_to_text).collect::<Vec<_>>().join(" "),
        Json::Obj(_) => String::new(),
    }
}

/// The Environment's multi-model trace column starts at byte 12.
fn trace_model_from_line(line: &str) -> Option<String> {
    if line.len() <= 12 || line.as_bytes().get(6) != Some(&b'.') {
        return None;
    }
    let model = line.get(12..)?.split_whitespace().next()?;
    (!model.is_empty()).then(|| model.to_string())
}

fn trace_detail_name(level: Out) -> &'static str {
    match level {
        Out::Low => "low",
        Out::Medium => "medium",
        Out::Always | Out::Never => "high",
    }
}

/// One `trace-history` record: `[time, detail, model, text]`. The
/// Environment's text-trace window reads index 3 (`61-trace-history.tcl`).
fn trace_record(record: &TraceHistoryRecord) -> String {
    let time = record
        .line
        .split_whitespace()
        .next()
        .and_then(|s| s.parse::<f64>().ok())
        .map(|s| (s * 1000.0).round() as i64)
        .unwrap_or(0);
    Json::Arr(vec![
        Json::Int(time),
        Json::Str(trace_detail_name(record.level).into()),
        Json::Str(record.model.clone()),
        Json::Str(record.line.clone()),
    ])
    .write()
}

fn history_time_arg(arg: Option<&Json>) -> Option<i64> {
    arg.and_then(|a| a.as_f64())
        .map(|s| (s * 1000.0).round() as i64)
}

fn record_time_ms(record: &str) -> Option<i64> {
    let v = crate::json::parse(record).ok()?;
    let Json::Arr(items) = v else {
        return None;
    };
    items
        .first()
        .and_then(|t| t.as_f64())
        .map(|t| t.round() as i64)
}

fn trace_detail_allows(record: &str, requested: &str) -> bool {
    let requested = requested.trim().to_ascii_lowercase();
    if requested.is_empty()
        || requested == "nil"
        || requested == "null"
        || requested == "t"
        || requested == "true"
        || requested == "all"
    {
        return true;
    }
    let Ok(Json::Arr(items)) = crate::json::parse(record) else {
        return true;
    };
    let detail = items
        .get(1)
        .and_then(|v| v.as_str())
        .unwrap_or("low")
        .to_ascii_lowercase();
    match requested.as_str() {
        "low" => detail == "low",
        "medium" => matches!(detail.as_str(), "low" | "medium"),
        "high" => true,
        _ => true,
    }
}

fn filter_history_records(
    records: Vec<String>,
    start: Option<&Json>,
    end: Option<&Json>,
    detail: Option<&Json>,
) -> Vec<String> {
    let start = history_time_arg(start);
    let end = history_time_arg(end);
    let detail = detail.and_then(|v| v.as_str());
    if start.is_none() && end.is_none() && detail.is_none() {
        return records;
    }
    records
        .into_iter()
        .filter(|r| {
            if let Some(detail) = detail {
                if !trace_detail_allows(r, detail) {
                    return false;
                }
            }
            let Some(t) = record_time_ms(r) else {
                return true;
            };
            start.map_or(true, |s| t >= s) && end.map_or(true, |e| t <= e)
        })
        .collect()
}

/// One `retrieval-history` record as JSON:
/// `[time_ms, request, [[name, text, params, activation-trace], â€¦]]`
/// (`other-files/retrieval-history.lisp`).
fn retrieval_record(r: &crate::engine::RetrievalRecord) -> String {
    let chunks: Vec<Json> = r
        .chunks
        .iter()
        .map(|c| {
            Json::Arr(vec![
                Json::Str(c.name.clone()),
                Json::Str(c.text.clone()),
                Json::Str(c.params.clone()),
                Json::Str(c.activation_trace.clone()),
            ])
        })
        .collect();
    Json::Arr(vec![
        Json::Int(r.time_ms),
        Json::Str(r.request.clone()),
        Json::Arr(chunks),
    ])
    .write()
}

/// One `buffer-history` segment as JSON: `[time_ms, [[row, â€¦], â€¦]]`
/// (`other-files/buffer-history.lisp`).
fn buffer_history_record(time_ms: i64, rows: &[Vec<String>]) -> String {
    let rows: Vec<Json> = rows
        .iter()
        .map(|r| Json::Arr(r.iter().cloned().map(Json::Str).collect()))
        .collect();
    Json::Arr(vec![Json::Int(time_ms), Json::Arr(rows)]).write()
}

/// One `visicon-history` entry as JSON: `[time_ms, snapshot, â€¦]`
/// (`other-files/perceptual-history.lisp`).
fn visicon_history_record(time_ms: i64, items: &[String]) -> String {
    let mut fields = vec![Json::Int(time_ms)];
    fields.extend(items.iter().cloned().map(Json::Str));
    Json::Arr(fields).write()
}

/// One `buffer-trace` record as JSON: `[time_ms, [summary, â€¦]]` where each
/// summary is `[name, busy, cleared, busy->free, error, error->clear, full,
/// modified, request, chunk-name, notes]` (`tools/buffer-trace.lisp`).
fn buffer_trace_record(time_ms: i64, rows: &[crate::engine::BufSummary]) -> String {
    let flag = Json::Bool;
    let rows: Vec<Json> = rows
        .iter()
        .map(|s| {
            Json::Arr(vec![
                Json::Str(s.name.clone()),
                flag(s.busy),
                flag(s.cleared),
                flag(s.busy_free),
                flag(s.error),
                flag(s.error_clear),
                flag(s.full),
                flag(s.modified),
                Json::Str(s.request.clone().unwrap_or_default()),
                Json::Str(s.chunk_name.clone().unwrap_or_default()),
                Json::Str(s.notes.clone().unwrap_or_default()),
            ])
        })
        .collect();
    Json::Arr(vec![Json::Int(time_ms), Json::Arr(rows)]).write()
}

/// A graphic-trace rectangle being built (`gt-rect`, `env-graphic-trace.lisp`).
#[derive(Default, Clone)]
struct GtRect {
    start: i64,
    end: Option<i64>,
    request: String,
    chunk: String,
    notes: String,
}

/// Whether an optional string field is present and non-empty (`check-bs-*`).
fn nonempty(s: Option<&str>) -> bool {
    s.map(|v| !v.is_empty()).unwrap_or(false)
}

/// `parse-trace-list` (`other-files/env-graphic-trace.lisp:186`): turn the
/// `buffer-trace` records into the graphic-trace canvas items. The first item
/// is `("size" N)`; the rest are `("rectangle" â€¦)` / `("label" â€¦)`.
fn graphic_trace_items(
    trace: &[(i64, Vec<crate::engine::BufSummary>)],
    vertical: bool,
    now_ms: i64,
) -> Vec<String> {
    let Some(first) = trace.first() else {
        return Vec::new();
    };
    let mut buffers: Vec<String> = first.1.iter().map(|s| s.name.clone()).collect();
    if buffers.is_empty() {
        return Vec::new();
    }
    buffers.sort();
    let n = buffers.len() as i64;
    let y_inc = std::cmp::min(50, 380 / n);
    let x_inc = std::cmp::min(190, 960 / n);
    let size = 100 + trace.last().map(|(t, _)| *t).unwrap_or(0);
    let mut all = vec![Json::Arr(vec![Json::Str("size".into()), Json::Int(size)]).write()];
    let mut y = 0i64;
    let mut x_coord = 0i64;
    let mut buffer_index = 0i64;
    for x in &buffers {
        let mut rects: Vec<GtRect> = Vec::new();
        let mut current: Option<GtRect> = None;
        for (ztime, summaries) in trace {
            let Some(rec) = summaries.iter().find(|s| s.name == *x) else {
                continue;
            };
            let req = nonempty(rec.request.as_deref());
            let chunk = nonempty(rec.chunk_name.as_deref());
            let notes = nonempty(rec.notes.as_deref());
            if let Some(cur) = current.as_mut() {
                if chunk {
                    cur.chunk = rec.chunk_name.clone().unwrap_or_default();
                }
                if notes {
                    cur.notes = rec.notes.clone().unwrap_or_default();
                }
                if !rec.busy || rec.busy_free || req {
                    cur.end = Some(*ztime);
                    rects.push(current.take().unwrap());
                    if req {
                        current = Some(GtRect {
                            start: *ztime,
                            end: None,
                            request: rec.request.clone().unwrap_or_default(),
                            chunk: String::new(),
                            notes: String::new(),
                        });
                    }
                }
            } else if rec.busy {
                let rect = GtRect {
                    start: *ztime,
                    end: None,
                    request: rec.request.clone().unwrap_or_default(),
                    chunk: rec.chunk_name.clone().unwrap_or_default(),
                    notes: rec.notes.clone().unwrap_or_default(),
                };
                if req && (chunk || (rec.error && !rec.error_clear) || rec.busy_free) {
                    rects.push(GtRect {
                        end: Some(*ztime),
                        ..rect
                    });
                } else {
                    current = Some(rect);
                }
            } else if req || chunk {
                rects.push(GtRect {
                    start: *ztime,
                    end: Some(*ztime),
                    request: rec.request.clone().unwrap_or_default(),
                    chunk: rec.chunk_name.clone().unwrap_or_default(),
                    notes: rec.notes.clone().unwrap_or_default(),
                });
            }
        }
        for z in &rects {
            let end = z.end.unwrap_or(now_ms);
            let lastcol = if x == "production" {
                z.request.clone()
            } else {
                z.chunk.clone()
            };
            let parts = if !vertical {
                vec![
                    Json::Str("rectangle".into()),
                    Json::Int(z.start),
                    Json::Int(y),
                    Json::Int(end),
                    Json::Int(y + y_inc),
                    Json::Int(buffer_index),
                    Json::Str(z.request.clone()),
                    Json::Str(z.chunk.clone()),
                    Json::Str(z.notes.clone()),
                    Json::Str(lastcol),
                    Json::Str(x.clone()),
                ]
            } else {
                vec![
                    Json::Str("rectangle".into()),
                    Json::Int(x_coord),
                    Json::Int(z.start),
                    Json::Int(x_coord + x_inc),
                    Json::Int(end),
                    Json::Int(buffer_index),
                    Json::Str(z.request.clone()),
                    Json::Str(z.chunk.clone()),
                    Json::Str(z.notes.clone()),
                    Json::Str(lastcol),
                    Json::Str(x.clone()),
                ]
            };
            all.push(Json::Arr(parts).write());
        }
        let label = if !vertical {
            vec![
                Json::Str("label".into()),
                Json::Str(x.clone()),
                Json::Int(y + y_inc / 2),
                Json::Int(buffer_index),
            ]
        } else {
            vec![
                Json::Str("label".into()),
                Json::Str(x.clone()),
                Json::Int(x_coord + x_inc / 2),
                Json::Int(buffer_index),
                Json::Int(x_inc),
            ]
        };
        all.push(Json::Arr(label).write());
        y += y_inc;
        x_coord += x_inc;
        buffer_index += 1;
    }
    all
}

/// The `production-history` info summary (`get-p-history-data`'s first row):
/// `[0, "info", why-not-list, [[production, printed-text], â€¦]]`.
fn production_info_summary(e: &crate::engine::Engine) -> Json {
    let why: Vec<Json> = e
        .production_history_why_not()
        .into_iter()
        .map(Json::Str)
        .collect();
    let prods: Vec<Json> = e
        .all_production_names()
        .into_iter()
        .map(|n| {
            let text = e.printed_production(&n).unwrap_or_default();
            Json::Arr(vec![Json::Str(n), Json::Str(text)])
        })
        .collect();
    Json::Arr(vec![
        Json::Int(0),
        Json::Str("info".into()),
        Json::Arr(why),
        Json::Arr(prods),
    ])
}

/// The recorded `production-history` records as JSON (`get-p-history-data`),
/// `[info, â€¦records oldest-first]`.
fn production_history_records(e: &crate::engine::Engine) -> Vec<String> {
    use crate::engine::PHistTag;
    let mut out = vec![production_info_summary(e)];
    for r in &e.production_history() {
        let info = Json::Arr(r.info.iter().map(|row| Json::Arr(row.clone())).collect());
        let rec = match r.tag {
            PHistTag::Start => Json::Arr(vec![Json::Int(r.time_ms), Json::Str("start".into())]),
            PHistTag::Stop => Json::Arr(vec![Json::Int(r.time_ms), Json::Str("stop".into()), info]),
            PHistTag::Reward => Json::Arr(vec![
                Json::Int(r.time_ms),
                Json::Str("reward".into()),
                r.reward
                    .map(|v| Json::Float(v as f64))
                    .unwrap_or(Json::Null),
                info,
            ]),
            PHistTag::Conflict => Json::Arr(vec![
                Json::Int(r.time_ms),
                Json::Str("conflict-resolution".into()),
                r.selected.clone().map(Json::Str).unwrap_or(Json::Null),
                Json::Arr(r.matched.iter().cloned().map(Json::Str).collect()),
                Json::Arr(r.mismatched.iter().cloned().map(Json::Str).collect()),
                info,
            ]),
        };
        out.push(rec);
    }
    out.into_iter().map(|j| j.write()).collect()
}

/// `compute-production-grid` (`other-files/production-history.lisp:1177`): the
/// info summary followed by each conflict resolution reduced to a per-
/// production status row.
fn production_grid_records(e: &crate::engine::Engine) -> Vec<String> {
    use crate::engine::PHistTag;
    let names = e.all_production_names();
    let mut out = vec![production_info_summary(e).write()];
    for r in &e.production_history() {
        if r.tag != PHistTag::Conflict {
            continue;
        }
        let mut row: Vec<Json> = Vec::new();
        for y in &names {
            let detail = r
                .info
                .iter()
                .find(|d| d.first().and_then(|x| x.as_str()) == Some(y));
            if r.selected.as_deref() == Some(y) {
                let d = detail.cloned().unwrap_or_default();
                row.push(Json::Arr(vec![
                    Json::Int(0),
                    d.get(1).cloned().unwrap_or(Json::Null),
                    d.get(2).cloned().unwrap_or(Json::Null),
                ]));
            } else if r.matched.contains(y) {
                let d = detail.cloned().unwrap_or_default();
                row.push(Json::Arr(vec![
                    Json::Int(1),
                    d.get(1).cloned().unwrap_or(Json::Null),
                    d.get(2).cloned().unwrap_or(Json::Null),
                ]));
            } else if r.mismatched.contains(y) {
                let d = detail.cloned().unwrap_or_default();
                row.push(Json::Arr(vec![
                    Json::Int(2),
                    d.get(1).cloned().unwrap_or(Json::Null),
                ]));
            } else {
                row.push(Json::Arr(vec![Json::Int(-1)]));
            }
        }
        out.push(
            Json::Arr(vec![
                Json::Int(r.time_ms),
                Json::Str("conflict-resolution".into()),
                Json::Bool(r.selected.is_some()),
                Json::Arr(row),
            ])
            .write(),
        );
    }
    out
}

/// Production-graph processors over `production-history`, emitted in the
/// canvas-item shape the Environment's Production Graph view consumes. The
/// Lisp Environment emits the same records from its own history processors.
fn production_graph_history_records(e: &Engine, mode: ProductionGraphMode) -> Vec<String> {
    let graph = e.production_graph_data(mode);
    // The Tcl Production Graph draws directly from these records, so unlike
    // the native Environment (which has its own layout pass) it needs real
    // node coordinates and link point lists.  Lay nodes out on a deterministic
    // grid; every page uses the same node positions.
    let cell_w = 190i64;
    let cell_h = 110i64;
    let margin = 80i64;
    let count = graph.nodes.len();
    let cols = if count == 0 {
        1
    } else {
        (count as f64).sqrt().ceil() as i64
    }
    .max(1);
    let rows = if count == 0 {
        1
    } else {
        ((count as i64) + cols - 1) / cols
    };
    let width = margin * 2 + cols * cell_w;
    let height = margin * 2 + rows * cell_h;
    let mut pos = std::collections::HashMap::new();
    for (i, node) in graph.nodes.iter().enumerate() {
        let col = i as i64 % cols;
        let row = i as i64 / cols;
        let cx = margin + col * cell_w + cell_w / 2;
        let cy = margin + row * cell_h + cell_h / 2;
        pos.insert(node.name.as_str(), (cx, cy));
    }

    let mut out = vec![Json::Arr(vec![
        Json::Str("size".into()),
        Json::Int(width),
        Json::Int(height),
    ])
    .write()];

    for (page, info) in graph.pages.iter().enumerate() {
        let page_num = page as u32;
        let mut items = Vec::new();
        for node in &graph.nodes {
            let color = if node.used { "black" } else { "gray" };
            let (cx, cy) = pos
                .get(node.name.as_str())
                .copied()
                .unwrap_or((width / 2, height / 2));
            let (x1, y1) = (cx - cell_w / 2 + 20, cy - 20);
            let (x2, y2) = (cx + cell_w / 2 - 20, cy + 20);
            items.push(Json::Arr(vec![
                Json::Str("label".into()),
                Json::Str(node.name.clone()),
                Json::Int(cx),
                Json::Int(cy),
                Json::Int(x1),
                Json::Int(y1),
                Json::Int(x2),
                Json::Int(y2),
                Json::Str(color.into()),
                Json::Str(node.text.clone()),
            ]));
            if node.starts.contains(&page_num) {
                items.push(Json::Arr(vec![
                    Json::Str("box".into()),
                    Json::Str(node.name.clone()),
                    Json::Int(x1),
                    Json::Int(y1),
                    Json::Int(x2),
                    Json::Int(y2),
                    Json::Str("green".into()),
                    Json::Int(1),
                ]));
            }
            if node.ends.contains(&page_num) {
                items.push(Json::Arr(vec![
                    Json::Str("box".into()),
                    Json::Str(node.name.clone()),
                    Json::Int(x1),
                    Json::Int(y1),
                    Json::Int(x2),
                    Json::Int(y2),
                    Json::Str("red".into()),
                    Json::Int(1),
                ]));
            }
            if let Some((_, value)) = node.utilities.iter().find(|(p, _)| *p == page_num) {
                items.push(Json::Arr(vec![
                    Json::Str("utility".into()),
                    Json::Str(node.name.clone()),
                    Json::Float(*value),
                ]));
            }
        }
        for edge in graph.edges.iter().filter(|edge| edge.page == page_num) {
            let from = pos.get(edge.from.as_str()).copied();
            let to = pos.get(edge.to.as_str()).copied();
            let points: Vec<Json> = match (from, to) {
                (Some((x1, y1)), Some((x2, y2))) => {
                    vec![Json::Int(x1), Json::Int(y1), Json::Int(x2), Json::Int(y2)]
                }
                _ => Vec::new(),
            };
            items.push(Json::Arr(vec![
                Json::Str("link".into()),
                Json::Str(edge.from.clone()),
                Json::Str(edge.to.clone()),
                Json::Str(if edge.dashed { "gray" } else { "black" }.into()),
                Json::Int(edge.count as i64),
                Json::Int(1),
                Json::Arr(points),
            ]));
        }
        if let Some(start) = info.start_ms {
            items.push(Json::Arr(vec![
                Json::Str("min_time".into()),
                Json::Int(start),
            ]));
        }
        if let Some(end) = info.end_ms {
            items.push(Json::Arr(vec![
                Json::Str("max_time".into()),
                Json::Int(end),
            ]));
        }
        out.push(Json::Arr(items).write());
    }
    out
}

/// Parse the Lisp history envelope (`{name, date, version, comment, data}`),
/// accepting the old bare-array form too.
fn parse_saved_history(text: &str) -> Option<(Option<String>, Vec<String>)> {
    let v = crate::json::parse(text).ok()?;
    match v {
        Json::Arr(records) => Some((None, records.iter().map(Json::write).collect())),
        Json::Obj(_) => {
            let data = v.get("data")?;
            let Json::Arr(records) = data else {
                return None;
            };
            let comment = v
                .get("comment")
                .and_then(|c| c.as_str())
                .map(str::to_string);
            Some((comment, records.iter().map(Json::write).collect()))
        }
        _ => None,
    }
}

fn blending_trace_records(records: &[crate::engine::BlendingRecord]) -> Vec<String> {
    records
        .iter()
        .map(|r| {
            Json::Arr(vec![
                Json::Int(r.time_ms),
                Json::Str(r.request.clone()),
                Json::Str(r.result.clone()),
                Json::Str(r.trace.clone()),
            ])
            .write()
        })
        .collect()
}

fn blending_environment_records(e: &crate::engine::Engine) -> Vec<String> {
    e.blending_history()
        .iter()
        .map(|r| {
            let chunks: Vec<Json> = r
                .chunks
                .iter()
                .map(|(name, act, p)| {
                    Json::Arr(vec![
                        Json::Str(name.clone()),
                        Json::Float(*act as f64),
                        Json::Float(*p as f64),
                        Json::Str(e.printed_chunk(name).unwrap_or_default()),
                    ])
                })
                .collect();
            Json::Arr(vec![
                Json::Int(r.time_ms),
                Json::Str(r.request.clone()),
                Json::Str(r.result.clone()),
                Json::Arr(chunks),
                Json::Str(r.trace.clone()),
            ])
            .write()
        })
        .collect()
}

/// Group record JSON strings into array chunks of ~`size` bytes (each chunk a
/// valid array, so the client can decode it independently).
fn chunk_records(records: &[String], size: usize) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut cur: Vec<&str> = Vec::new();
    let mut cur_len = 2usize; // `[]`
    for rec in records {
        if !cur.is_empty() && cur_len + rec.len() + 1 > size {
            chunks.push(format!("[{}]", cur.join(",")));
            cur.clear();
            cur_len = 2;
        }
        cur_len += rec.len() + 1;
        cur.push(rec);
    }
    if !cur.is_empty() {
        chunks.push(format!("[{}]", cur.join(",")));
    }
    chunks
}

/// A `Vec<String>` (or `None`) as JSON string values.
fn strings(v: Option<Vec<String>>) -> Vec<Json> {
    v.unwrap_or_default().into_iter().map(Json::Str).collect()
}

/// A flat `[slot, value, â€¦]` list (a visicon feature spec) â†’ engine slot pairs.
fn flat_slots(j: &Json) -> Vec<(String, Sexp)> {
    let items = match j {
        Json::Arr(a) => a,
        _ => return Vec::new(),
    };
    let mut out = Vec::new();
    let mut i = 0;
    while i + 1 < items.len() {
        let key = json_to_text(&items[i]).to_uppercase();
        out.push((key, json_to_sexp(&items[i + 1])));
        i += 2;
    }
    out
}

/// Coerce a JSON list (or scalar) into `f64`s for the stats commands. Nested
/// matrices (the Siegler response tables) flatten row-major, matching
/// `numbers-list` (`act-gui-interface.lisp`).
fn num_list(j: Option<&Json>) -> Vec<f64> {
    fn collect(j: &Json, out: &mut Vec<f64>) {
        match j {
            Json::Arr(a) => {
                for x in a {
                    collect(x, out);
                }
            }
            Json::Int(i) => out.push(*i as f64),
            Json::Float(x) => out.push(*x),
            _ => {}
        }
    }
    let mut out = Vec::new();
    if let Some(j) = j {
        collect(j, &mut out);
    }
    out
}

/// `correlation` (`commands/misc-cmds.lisp`): Pearson's r over two lists.
fn correlation(a: &[f64], b: &[f64]) -> f64 {
    let n = a.len().min(b.len());
    if n == 0 {
        return 0.0;
    }
    let (a, b) = (&a[..n], &b[..n]);
    let ma = a.iter().sum::<f64>() / n as f64;
    let mb = b.iter().sum::<f64>() / n as f64;
    let mut num = 0.0;
    let mut da = 0.0;
    let mut db = 0.0;
    for i in 0..n {
        let x = a[i] - ma;
        let y = b[i] - mb;
        num += x * y;
        da += x * x;
        db += y * y;
    }
    if da == 0.0 || db == 0.0 {
        0.0
    } else {
        num / (da.sqrt() * db.sqrt())
    }
}

/// `mean-deviation` (`act-gui-interface.lisp:1567`): the RMSD between two lists.
fn mean_deviation(a: &[f64], b: &[f64]) -> f64 {
    let n = a.len().min(b.len());
    if n == 0 {
        return 0.0;
    }
    let ss: f64 = (0..n).map(|i| (a[i] - b[i]).powi(2)).sum();
    (ss / n as f64).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::Json;

    struct NoRemote;
    impl Remote for NoRemote {
        fn call(&mut self, _n: &str, _m: Option<&str>, _a: Vec<Json>) -> Result<Vec<Json>, String> {
            Err("no remote client".into())
        }
    }

    fn fixture_root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures")
            .join("models")
    }

    fn fixture_model(name: &str) -> String {
        fixture_root()
            .join(name.replace(';', std::path::MAIN_SEPARATOR_STR))
            .to_string_lossy()
            .into_owned()
    }

    /// The canonical one-file multi-model fixture (COUNT, SEMANTIC, ADDITION).
    fn multi_model_fixture() -> String {
        fixture_model("examples;multiple-models;unit-1-together-1-mp.lisp")
    }

    #[test]
    fn logical_model_paths_are_rejected() {
        assert!(filesystem_path("ACT-R:tutorial;unit1;count.lisp").is_err());
        assert!(filesystem_path("tutorial;unit1;count.lisp").is_err());
        assert_eq!(
            filesystem_path("models/count.lisp").unwrap(),
            PathBuf::from("models/count.lisp")
        );
        assert_eq!(
            filesystem_path("C:\\models\\count.lisp").unwrap(),
            PathBuf::from("C:\\models\\count.lisp")
        );
    }

    #[test]
    fn start_pipe_connection_declines_socket_fallback() {
        let mut s = Session::new((100, 0));
        let mut remote = NoRemote;
        let v = s
            .evaluate("start-pipe-connection", None, &[], &mut remote)
            .unwrap();
        assert_eq!(v, vec![Json::Bool(false)]);
    }

    #[test]
    fn correlation_and_rmsd_match_the_lisp() {
        // Perfect positive / negative correlation.
        assert!((correlation(&[1.0, 2.0, 3.0], &[2.0, 4.0, 6.0]) - 1.0).abs() < 1e-9);
        assert!((correlation(&[1.0, 2.0, 3.0], &[6.0, 4.0, 2.0]) + 1.0).abs() < 1e-9);
        // `mean-deviation` is the RMSD (`act-gui-interface.lisp:1567`).
        assert!((mean_deviation(&[0.0, 0.0], &[3.0, 4.0]) - 12.5f64.sqrt()).abs() < 1e-9);
    }

    #[test]
    fn loads_runs_and_streams_a_trace() {
        let root = fixture_root();
        if !root.is_dir() {
            return; // vendored fixtures not available
        }
        let mut s = Session::new((100, 0));
        let mut remote = NoRemote;
        s.evaluate(
            "load-act-r-model",
            None,
            &[Json::Str(fixture_model("tutorial;unit1;count.lisp"))],
            &mut remote,
        )
        .unwrap();
        assert_eq!(s.current_model(), Some("COUNT"));
        s.evaluate("run", None, &[Json::Int(10)], &mut remote)
            .unwrap();
        let trace = s.take_trace();
        assert!(
            trace.iter().any(|l| l.contains("PRODUCTION-FIRED")),
            "expected a production trace, got {trace:?}"
        );
        // The trace is drained.
        assert!(s.take_trace().is_empty());
    }

    #[test]
    fn environment_nil_model_sentinel_uses_the_current_model() {
        let root = fixture_root();
        if !root.is_dir() {
            return; // vendored fixtures not available
        }
        let mut s = Session::new((100, 0));
        let mut remote = NoRemote;
        // The Tcl Environment sends the literal string "nil" when no model is
        // selected (`new-server.tcl`); it must not be treated as a model name.
        s.evaluate("act-r-version", Some("nil"), &[], &mut remote)
            .unwrap();
        s.evaluate(
            "load-act-r-code",
            Some("nil"),
            &[Json::Str(fixture_model("tutorial;unit1;addition.lisp"))],
            &mut remote,
        )
        .unwrap();
        assert_eq!(s.current_model(), Some("ADDITION"));
        let models = s
            .evaluate("mp-models", Some("nil"), &[], &mut remote)
            .unwrap();
        match models.first() {
            Some(Json::Arr(a)) => {
                let names: Vec<&str> = a.iter().filter_map(|x| x.as_str()).collect();
                assert_eq!(names, vec!["ADDITION"]);
            }
            other => panic!("mp-models returned {other:?}"),
        }
        // The sentinel also clears the selection when passed as an argument.
        s.evaluate(
            "set-current-model",
            None,
            &[Json::Str("nil".into())],
            &mut remote,
        )
        .unwrap();
        assert_eq!(s.current_model(), None);
    }

    #[test]
    fn semantic_load_warnings_are_streamed() {
        let root = fixture_root();
        if !root.is_dir() {
            return;
        }
        let mut s = Session::new((100, 0));
        let mut remote = NoRemote;
        s.add_remote("sink", None, Some("me".into()));
        s.add_monitor("warning-trace", "sink", MonitorWhen::Simple);
        s.evaluate(
            "load-act-r-model",
            None,
            &[Json::Str(fixture_model("tutorial;unit1;semantic.lisp"))],
            &mut remote,
        )
        .unwrap();
        let trace = s.take_trace_events();
        for name in ["CATEGORY", "PENDING", "YES", "NO"] {
            let warning = format!("Creating chunk {name} with no slots");
            assert!(
                trace
                    .iter()
                    .any(|(line, kind)| *kind == TraceKind::Warning && line.contains(&warning)),
                "{trace:?}"
            );
        }
    }

    #[test]
    fn model_v_nil_suppresses_run_trace() {
        let root = fixture_root();
        if !root.is_dir() {
            return;
        }
        let mut s = Session::new((100, 0));
        let mut remote = NoRemote;
        s.evaluate(
            "load-act-r-model",
            None,
            &[Json::Str(fixture_model(
                "tutorial;unit4;zbrodoff-model.lisp",
            ))],
            &mut remote,
        )
        .unwrap();
        assert!(s.take_trace().is_empty());
        s.evaluate("run", None, &[Json::Int(1)], &mut remote)
            .unwrap();
        assert!(s.take_trace().is_empty());
    }

    #[test]
    fn malformed_model_file_is_rejected() {
        let root = fixture_root();
        if !root.is_dir() {
            return;
        }
        let mut s = Session::new((100, 0));
        let mut remote = NoRemote;
        let err = s
            .evaluate(
                "load-act-r-model",
                None,
                &[Json::Str(fixture_model(
                    "tutorial;unit1;broken-addition.lisp",
                ))],
                &mut remote,
            )
            .unwrap_err();
        assert!(err.contains("parse error"), "{err}");
    }

    #[test]
    fn invalid_move_cursor_location_warns() {
        let mut s = Session::new((100, 0));
        let mut remote = NoRemote;
        s.add_remote("sink", None, Some("me".into()));
        s.add_monitor("warning-trace", "sink", MonitorWhen::Simple);
        s.load_source(
            "(define-model move-test \
             (chunk-type goal state) \
             (define-chunks (start-pos screen-x 100 screen-y 0)) \
             (p start ?goal> buffer empty ==> +goal> +manual> isa move-cursor loc start-pos))",
        )
        .unwrap();
        s.evaluate("run", None, &[Json::Int(1)], &mut remote)
            .unwrap();
        let trace = s.take_trace();
        assert!(
            trace
                .iter()
                .any(|line| line
                    .contains("No valid location could be generated from NIL or START-POS")),
            "{trace:?}"
        );
    }

    #[test]
    fn model_body_output_is_streamed() {
        let mut s = Session::new((100, 0));
        s.add_remote("sink", None, Some("me".into()));
        s.add_monitor("model-trace", "sink", MonitorWhen::Simple);
        s.load_source("(define-model output-test (sgp :v t) (model-output \"hello\"))")
            .unwrap();
        let trace = s.take_trace();
        assert!(trace.iter().any(|line| line == "hello"), "{trace:?}");
    }

    #[test]
    fn invalid_scheduled_commands_are_skipped_silently() {
        let root = fixture_root();
        if !root.is_dir() {
            return;
        }
        let mut s = Session::new((100, 0));
        let mut remote = NoRemote;
        s.add_remote("sink", None, Some("me".into()));
        s.add_monitor("warning-trace", "sink", MonitorWhen::Simple);
        s.evaluate(
            "load-act-r-model",
            None,
            &[Json::Str(fixture_model(
                "tutorial;unit7;utility-learning-issues-model.lisp",
            ))],
            &mut remote,
        )
        .unwrap();
        let load = s.take_trace();
        assert!(
            load.iter()
                .any(|line| line.contains("Can't schedule \"utility-learning-issues-choose\"")),
            "{load:?}"
        );
        s.evaluate("run", None, &[Json::Int(1)], &mut remote)
            .unwrap();
        let trace = s.take_trace();
        assert!(
            !trace
                .iter()
                .any(|line| line.contains("utility-learning-issues-choose")),
            "{trace:?}"
        );
    }

    fn stepper_fixture() -> String {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures")
            .join("stepper")
            .join("stepper-model.lisp")
            .to_string_lossy()
            .into_owned()
    }

    #[test]
    fn stepper_pauses_before_and_updates_after_an_event() {
        let model = stepper_fixture();
        if !PathBuf::from(&model).is_file() {
            return;
        }
        let mut s = Session::new((100, 0));
        let mut remote = NoRemote;
        s.add_remote("next-event", Some("next-event".into()), None);
        s.add_remote("update-event", Some("update-event".into()), None);
        s.evaluate("load-act-r-model", None, &[Json::Str(model)], &mut remote)
            .unwrap();
        let started = s
            .evaluate(
                "start-stepper",
                None,
                &[
                    Json::Bool(false),
                    Json::Bool(false),
                    Json::Str("next-event".into()),
                    Json::Str("update-event".into()),
                ],
                &mut remote,
            )
            .unwrap();
        assert_eq!(started[0], Json::Bool(true));
        let id = started[1].as_str().unwrap().to_string();
        s.evaluate(
            "set-stepper-ready",
            None,
            &[Json::Str(id.clone())],
            &mut remote,
        )
        .unwrap();

        let (limit, full, should_run) = s.run_begin("run", 10.0);
        assert!(should_run);
        assert_eq!(
            s.run_slice_reason(limit, full).unwrap(),
            RunStop::StepperPause
        );
        let (cmd, _model, args) = s.take_stepper_pause().unwrap();
        assert_eq!(cmd, "next-event");
        assert!(args[0].as_str().unwrap().contains("SET-BUFFER-CHUNK GOAL"));

        s.evaluate("step-stepper", None, &[Json::Str(id.clone())], &mut remote)
            .unwrap();
        assert_eq!(
            s.run_slice_reason(limit, full).unwrap(),
            RunStop::StepperUpdate
        );
        let (cmd, _model, args) = s.take_stepper_update().unwrap();
        assert_eq!(cmd, "update-event");
        assert_eq!(args.len(), 7);
        assert!(args[0].as_str().unwrap().contains("SET-BUFFER-CHUNK GOAL"));

        s.evaluate("stop-stepper", None, &[Json::Str(id)], &mut remote)
            .unwrap();
    }

    #[test]
    fn multi_model_stepper_reports_the_paused_model() {
        let root = fixture_root();
        if !root.is_dir() {
            return;
        }
        let mut s = Session::new((100, 0));
        let mut remote = NoRemote;
        s.add_remote("next-event", Some("next-event".into()), None);
        s.add_remote("update-event", Some("update-event".into()), None);
        s.evaluate(
            "load-act-r-model",
            None,
            &[Json::Str(multi_model_fixture())],
            &mut remote,
        )
        .unwrap();
        let started = s
            .evaluate(
                "start-stepper",
                None,
                &[
                    Json::Bool(false),
                    Json::Bool(false),
                    Json::Str("next-event".into()),
                    Json::Str("update-event".into()),
                ],
                &mut remote,
            )
            .unwrap();
        let id = started[1].as_str().unwrap().to_string();
        s.evaluate(
            "set-stepper-ready",
            None,
            &[Json::Str(id.clone())],
            &mut remote,
        )
        .unwrap();
        let (limit, full, should_run) = s.run_begin("run", 1.0);
        assert!(should_run);
        assert_eq!(
            s.run_slice_reason(limit, full).unwrap(),
            RunStop::StepperPause
        );
        let (_, model, _) = s.take_stepper_pause().unwrap();
        assert!(model.is_some());
        s.evaluate("stop-stepper", None, &[Json::Str(id)], &mut remote)
            .unwrap();
    }

    #[test]
    fn stepper_tutoring_conflict_payload() {
        let model = stepper_fixture();
        if !PathBuf::from(&model).is_file() {
            return;
        }
        let mut s = Session::new((100, 0));
        let mut remote = NoRemote;
        s.add_remote("next-event", Some("next-event".into()), None);
        s.add_remote("update-event", Some("update-event".into()), None);
        s.evaluate("load-act-r-model", None, &[Json::Str(model)], &mut remote)
            .unwrap();
        let started = s
            .evaluate(
                "start-stepper",
                None,
                &[
                    Json::Bool(false),
                    Json::Bool(true),
                    Json::Str("next-event".into()),
                    Json::Str("update-event".into()),
                ],
                &mut remote,
            )
            .unwrap();
        let id = started[1].as_str().unwrap().to_string();
        s.evaluate(
            "set-stepper-ready",
            None,
            &[Json::Str(id.clone())],
            &mut remote,
        )
        .unwrap();
        let (limit, full, _) = s.run_begin("run", 10.0);
        let mut found = false;
        for _ in 0..40 {
            match s.run_slice_reason(limit, full).unwrap() {
                RunStop::StepperPause => {
                    let _ = s.take_stepper_pause();
                    s.evaluate("step-stepper", None, &[Json::Str(id.clone())], &mut remote)
                        .unwrap();
                }
                RunStop::StepperUpdate => {
                    let (_, _model, args) = s.take_stepper_update().unwrap();
                    if args.get(2).and_then(|v| v.as_str()) == Some("conflict-resolution") {
                        let data = s
                            .evaluate("update-stepper", None, &[Json::Bool(false)], &mut remote)
                            .unwrap();
                        assert!(matches!(data.first(), Some(Json::Arr(rows)) if !rows.is_empty()));
                        found = true;
                        break;
                    }
                }
                RunStop::DeviceAction
                | RunStop::FiredCommand
                | RunStop::ModuleCallback
                | RunStop::Continue => continue,
                RunStop::Finished => break,
            }
        }
        assert!(found, "never reached conflict-resolution tutoring");
        s.evaluate("stop-stepper", None, &[Json::Str(id)], &mut remote)
            .unwrap();
    }

    fn started_stepper(step_all: bool) -> (Session, String) {
        let model = stepper_fixture();
        let mut s = Session::new((100, 0));
        let mut remote = NoRemote;
        s.add_remote("next-event", Some("next-event".into()), None);
        s.add_remote("update-event", Some("update-event".into()), None);
        s.evaluate("load-act-r-model", None, &[Json::Str(model)], &mut remote)
            .unwrap();
        let started = s
            .evaluate(
                "start-stepper",
                None,
                &[
                    Json::Bool(step_all),
                    Json::Bool(false),
                    Json::Str("next-event".into()),
                    Json::Str("update-event".into()),
                ],
                &mut remote,
            )
            .unwrap();
        let id = started[1].as_str().unwrap().to_string();
        s.evaluate(
            "set-stepper-ready",
            None,
            &[Json::Str(id.clone())],
            &mut remote,
        )
        .unwrap();
        (s, id)
    }

    #[test]
    fn stepper_production_constraint_and_update_details() {
        let model = stepper_fixture();
        if !PathBuf::from(&model).is_file() {
            return;
        }
        let (mut s, id) = started_stepper(false);
        let mut remote = NoRemote;
        let (limit, full, _) = s.run_begin("run", 10.0);
        assert_eq!(
            s.run_slice_reason(limit, full).unwrap(),
            RunStop::StepperPause
        );
        let _ = s.take_stepper_pause().unwrap();
        let stepped = s
            .evaluate(
                "step-stepper",
                None,
                &[
                    Json::Str(id.clone()),
                    Json::Bool(false),
                    Json::Str("production".into()),
                    Json::Str("GOT-HIT".into()),
                ],
                &mut remote,
            )
            .unwrap();
        assert_eq!(stepped[0], Json::Bool(true));
        assert_eq!(
            s.run_slice_reason(limit, full).unwrap(),
            RunStop::StepperUpdate
        );
        let _ = s.take_stepper_update().unwrap();
        assert_eq!(
            s.run_slice_reason(limit, full).unwrap(),
            RunStop::StepperPause
        );
        let (_, _model, args) = s.take_stepper_pause().unwrap();
        assert!(args[0]
            .as_str()
            .unwrap()
            .contains("PRODUCTION-SELECTED GOT-HIT"));

        s.evaluate("step-stepper", None, &[Json::Str(id.clone())], &mut remote)
            .unwrap();
        assert_eq!(
            s.run_slice_reason(limit, full).unwrap(),
            RunStop::StepperUpdate
        );
        let (_, _model, args) = s.take_stepper_update().unwrap();
        assert_eq!(args[2], Json::Str("production-selected".into()));
        let detail = s
            .evaluate(
                "update-stepper",
                None,
                &[Json::Str("GOT-HIT".into())],
                &mut remote,
            )
            .unwrap();
        assert_eq!(detail.len(), 4);
        assert!(detail[0]
            .as_str()
            .unwrap()
            .contains("Parameters for production GOT-HIT"));
        assert!(detail[1].as_str().unwrap().contains("VALUE: ONE"));
        assert!(detail[2].as_str().unwrap().contains("(P GOT-HIT"));
        assert!(matches!(detail[3], Json::Arr(_)));
        s.evaluate("stop-stepper", None, &[Json::Str(id)], &mut remote)
            .unwrap();
    }

    /// A remote that records callbacks, for monitor registration tests.
    #[derive(Default)]
    struct ModelMonitor {
        calls: Vec<(String, Option<String>, Vec<Json>)>,
    }
    impl Remote for ModelMonitor {
        fn call(
            &mut self,
            name: &str,
            model: Option<&str>,
            args: Vec<Json>,
        ) -> Result<Vec<Json>, String> {
            self.calls
                .push((name.to_string(), model.map(str::to_string), args));
            Ok(vec![Json::Bool(true)])
        }
    }

    #[test]
    fn creating_model_monitor_and_mp_models_report_loaded_model() {
        let root = fixture_root();
        if !root.is_dir() {
            return;
        }
        let mut s = Session::new((100, 0));
        let mut remote = ModelMonitor::default();
        s.add_remote("env-current-add", Some("env-current-add".into()), None);
        s.add_monitor("creating-model", "env-current-add", MonitorWhen::Simple);
        s.evaluate(
            "load-act-r-model",
            None,
            &[Json::Str(fixture_model("tutorial;unit1;count.lisp"))],
            &mut remote,
        )
        .unwrap();
        assert_eq!(
            remote.calls,
            vec![(
                "env-current-add".to_string(),
                Some("COUNT".to_string()),
                vec![Json::Str("COUNT".into())],
            )]
        );
        assert_eq!(
            s.evaluate("mp-models", None, &[], &mut remote).unwrap(),
            vec![Json::Arr(vec![Json::Str("COUNT".into())])]
        );
    }

    #[test]
    fn environment_sessions_load_and_switch_models() {
        let root = fixture_root();
        if !root.is_dir() {
            return;
        }
        let mut s = Session::new((100, 0));
        let mut r = NoRemote;
        s.evaluate(
            "load-act-r-model",
            None,
            &[Json::Str(multi_model_fixture())],
            &mut r,
        )
        .unwrap();
        assert_eq!(
            s.evaluate("mp-models", None, &[], &mut r).unwrap(),
            vec![Json::Arr(vec![
                Json::Str("COUNT".into()),
                Json::Str("SEMANTIC".into()),
                Json::Str("ADDITION".into())
            ])]
        );
        assert_eq!(
            s.evaluate("current-model", None, &[], &mut r).unwrap(),
            vec![Json::Str("ADDITION".into())]
        );
        s.evaluate(
            "set-current-model",
            None,
            &[Json::Str("COUNT".into())],
            &mut r,
        )
        .unwrap();
        assert_eq!(
            s.evaluate("current-model", None, &[], &mut r).unwrap(),
            vec![Json::Str("COUNT".into())]
        );
    }

    #[test]
    fn retrieval_history_is_per_model() {
        let root = fixture_root();
        if !root.is_dir() {
            return;
        }
        let mut s = Session::new((100, 0));
        let mut r = NoRemote;
        s.evaluate(
            "load-act-r-model",
            None,
            &[Json::Str(multi_model_fixture())],
            &mut r,
        )
        .unwrap();
        s.evaluate(
            "record-history",
            Some("COUNT"),
            &[Json::Str("retrieval-history".into())],
            &mut r,
        )
        .unwrap();
        s.evaluate(
            "record-history",
            Some("ADDITION"),
            &[Json::Str("retrieval-history".into())],
            &mut r,
        )
        .unwrap();
        s.evaluate("run", None, &[Json::Int(10)], &mut r).unwrap();

        s.evaluate(
            "set-current-model",
            None,
            &[Json::Str("COUNT".into())],
            &mut r,
        )
        .unwrap();
        let count = s.history_records("RETRIEVAL-HISTORY").unwrap();
        assert!(!count.is_empty(), "COUNT produced no retrieval history");
        s.evaluate(
            "set-current-model",
            None,
            &[Json::Str("ADDITION".into())],
            &mut r,
        )
        .unwrap();
        let addition = s.history_records("RETRIEVAL-HISTORY").unwrap();
        assert!(
            !addition.is_empty(),
            "ADDITION produced no retrieval history"
        );
        assert_ne!(count, addition, "model histories were mixed");
    }

    /// A client-command handler that records the display ops it receives
    /// (`visible-virtual-window` protocol) and accepts every `check`.
    #[derive(Default)]
    struct VvRemote {
        ops: Vec<Vec<Json>>,
    }
    impl Remote for VvRemote {
        fn call(
            &mut self,
            _name: &str,
            _model: Option<&str>,
            args: Vec<Json>,
        ) -> Result<Vec<Json>, String> {
            self.ops.push(args);
            Ok(vec![Json::Bool(true)])
        }
    }

    /// The visible-virtual window protocol: `check` on open, then the item
    /// ops, dispatched to the client handler.
    #[test]
    fn visible_window_protocol() {
        let root = fixture_root();
        if !root.is_dir() {
            return; // vendored fixtures not available
        }
        let mut s = Session::new((100, 0));
        let mut r = VvRemote::default();
        s.evaluate(
            "load-act-r-model",
            None,
            &[Json::Str(fixture_model("tutorial;unit1;count.lisp"))],
            &mut r,
        )
        .unwrap();
        // Register the handler command, then the virtual-window handler.
        s.add_remote("env-vv", Some("env-vv".into()), None);
        s.evaluate(
            "add-virtual-window-handler",
            None,
            &[Json::Str("env-vv".into())],
            &mut r,
        )
        .unwrap();
        assert_eq!(
            s.evaluate("visible-virtuals-available?", None, &[], &mut r)
                .unwrap()[0],
            Json::Bool(true)
        );

        // Window ops are wrapped in one list for the Tcl handler.
        let flat = |o: &Vec<Json>| match o.first() {
            Some(Json::Arr(a)) => a.clone(),
            _ => o.clone(),
        };
        let verb = |o: &Vec<Json>| {
            flat(o)
                .first()
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string()
        };
        s.evaluate(
            "open-exp-window",
            None,
            &[
                Json::Str("Test".into()),
                Json::Obj(vec![
                    ("x".into(), Json::Int(10)),
                    ("y".into(), Json::Int(20)),
                    ("width".into(), Json::Int(100)),
                    ("height".into(), Json::Int(80)),
                ]),
            ],
            &mut r,
        )
        .unwrap();
        assert!(r.ops.iter().any(|o| verb(o) == "check"));
        assert!(r.ops.iter().any(|o| verb(o) == "open"));

        s.evaluate(
            "add-text-to-exp-window",
            None,
            &[
                Json::Str("hi".into()),
                Json::Obj(vec![("x".into(), Json::Int(5)), ("y".into(), Json::Int(6))]),
            ],
            &mut r,
        )
        .unwrap();
        let text = r
            .ops
            .iter()
            .find_map(|o| (verb(o) == "text").then(|| flat(o)))
            .expect("text op");
        assert!(text[2]
            .as_str()
            .map(|s| s.starts_with("TEXT-VDI"))
            .unwrap_or(false));
    }

    /// `record-history "trace-history"` captures the trace and the
    /// incremental protocol streams it back in JSON chunks.
    #[test]
    fn trace_history_incremental() {
        let root = fixture_root();
        if !root.is_dir() {
            return; // vendored fixtures not available
        }
        let mut s = Session::new((100, 0));
        let mut r = NoRemote;
        s.evaluate(
            "load-act-r-model",
            None,
            &[Json::Str(fixture_model("tutorial;unit1;count.lisp"))],
            &mut r,
        )
        .unwrap();
        s.evaluate(
            "record-history",
            None,
            &[Json::Str("trace-history".into())],
            &mut r,
        )
        .unwrap();
        s.evaluate("run", None, &[Json::Int(10)], &mut r).unwrap();
        let _ = s.take_trace(); // drain the run's trace into the history

        let avail = s
            .evaluate(
                "history-data-available",
                None,
                &[Json::Str("trace-history".into())],
                &mut r,
            )
            .unwrap();
        assert_eq!(avail[0], Json::Bool(true));

        let id = s
            .evaluate(
                "start-incremental-history-data",
                None,
                &[Json::Str("trace-history".into()), Json::Int(16000)],
                &mut r,
            )
            .unwrap()[0]
            .clone();
        assert!(matches!(id, Json::Int(_)), "expected an id, got {id:?}");

        let mut chunks = 0;
        loop {
            let got = s
                .evaluate("get-incremental-history-data", None, &[id.clone()], &mut r)
                .unwrap();
            if got.is_empty() {
                // The Tcl Environment's fetch loop ends on an empty result;
                // `[""]` would arrive there as `{}` and loop forever.
                break;
            }
            let c = got
                .first()
                .and_then(|x| x.as_str())
                .unwrap_or_else(|| panic!("unexpected incremental result: {got:?}"));
            assert!(
                !c.is_empty(),
                "end-of-stream must be an empty result, not [\"\"]"
            );
            assert!(c.starts_with('['), "chunk not JSON array: {c}");
            chunks += 1;
            assert!(chunks < 1000, "incremental stream did not terminate");
        }
        assert!(chunks >= 1, "expected at least one chunk");
    }

    #[test]
    fn history_start_and_end_filters() {
        let root = fixture_root();
        if !root.is_dir() {
            return;
        }
        let mut s = Session::new((100, 0));
        let mut r = NoRemote;
        s.evaluate(
            "load-act-r-model",
            None,
            &[Json::Str(fixture_model("tutorial;unit1;count.lisp"))],
            &mut r,
        )
        .unwrap();
        s.evaluate(
            "record-history",
            None,
            &[Json::Str("trace-history".into())],
            &mut r,
        )
        .unwrap();
        s.evaluate("run", None, &[Json::Int(10)], &mut r).unwrap();
        let _ = s.take_trace();

        let none = s
            .evaluate(
                "history-data-available",
                None,
                &[
                    Json::Str("trace-history".into()),
                    Json::Int(100),
                    Json::Int(200),
                ],
                &mut r,
            )
            .unwrap();
        assert!(none.is_empty(), "no-data must be an empty result for Tcl");

        let some = s
            .evaluate(
                "history-data-available",
                None,
                &[
                    Json::Str("trace-history".into()),
                    Json::Float(0.0),
                    Json::Float(1.0),
                ],
                &mut r,
            )
            .unwrap();
        assert_eq!(some[0], Json::Bool(true));

        let id = s
            .evaluate(
                "start-incremental-history-data",
                None,
                &[
                    Json::Str("trace-history".into()),
                    Json::Int(16000),
                    Json::Null,
                    Json::Float(0.0),
                    Json::Float(0.2),
                ],
                &mut r,
            )
            .unwrap()[0]
            .clone();
        let chunk = s
            .evaluate("get-incremental-history-data", None, &[id], &mut r)
            .unwrap();
        let Json::Arr(records) = crate::json::parse(chunk[0].as_str().unwrap()).unwrap() else {
            panic!("filtered trace is not an array");
        };
        assert!(!records.is_empty());
        for rec in records {
            let Json::Arr(fields) = rec else {
                panic!("trace record is not an array");
            };
            let t = fields[0].as_f64().unwrap();
            assert!((0.0..=200.0).contains(&t), "record outside range: {t}");
        }
    }

    /// `record-history "retrieval-history"` records DM retrievals in the
    /// Environment's record shape.
    #[test]
    fn retrieval_history_records() {
        let root = fixture_root();
        if !root.is_dir() {
            return; // vendored fixtures not available
        }
        let mut s = Session::new((100, 0));
        let mut r = NoRemote;
        s.evaluate(
            "load-act-r-model",
            None,
            &[Json::Str(fixture_model("tutorial;unit1;count.lisp"))],
            &mut r,
        )
        .unwrap();
        s.evaluate(
            "record-history",
            None,
            &[Json::Str("retrieval-history".into())],
            &mut r,
        )
        .unwrap();
        s.evaluate("run", None, &[Json::Int(10)], &mut r).unwrap();

        let avail = s
            .evaluate(
                "history-data-available",
                None,
                &[Json::Str("retrieval-history".into())],
                &mut r,
            )
            .unwrap();
        assert_eq!(avail[0], Json::Bool(true), "count.lisp retrieves");

        let id = s
            .evaluate(
                "start-incremental-history-data",
                None,
                &[Json::Str("retrieval-history".into()), Json::Int(16000)],
                &mut r,
            )
            .unwrap()[0]
            .clone();
        let chunk = s
            .evaluate("get-incremental-history-data", None, &[id], &mut r)
            .unwrap();
        let text = chunk[0].as_str().unwrap();
        let Json::Arr(recs) = crate::json::parse(text).unwrap() else {
            panic!("history payload is not a JSON array");
        };
        assert!(!recs.is_empty(), "expected at least one retrieval record");
        let Json::Arr(fields) = &recs[0] else {
            panic!("record is not an array");
        };
        assert!(matches!(fields[0], Json::Int(_)), "record[0] = time");
        assert!(matches!(fields[1], Json::Str(_)), "record[1] = request");
        let Json::Arr(chunks) = &fields[2] else {
            panic!("record[2] is not the chunk set");
        };
        // Each chunk: [name, text, params, activation-trace].
        let Json::Arr(ci) = &chunks[0] else {
            panic!("chunk record is not an array");
        };
        assert_eq!(ci.len(), 4);
        // A real candidate's params carry the sdp activation block.
        let real = chunks.iter().find_map(|c| match c {
            Json::Arr(f) if f.first().and_then(|x| x.as_str()) != Some(":retrieval-failure") => {
                Some(f)
            }
            _ => None,
        });
        if let Some(f) = real {
            let params = f[2].as_str().unwrap_or("");
            assert!(
                params.contains(":Activation") && params.contains(":Base-Level"),
                "params sdp block: {params:?}"
            );
        }
    }

    /// `saved-activation-history` lists the request times with saved `:sact`
    /// data and the chunks considered at each time.
    #[test]
    fn saved_activation_history_lists_times_and_chunks() {
        let root = fixture_root();
        if !root.is_dir() {
            return; // vendored fixtures not available
        }
        let mut s = Session::new((100, 0));
        let mut r = NoRemote;
        s.evaluate(
            "load-act-r-model",
            None,
            &[Json::Str(fixture_model("tutorial;unit1;count.lisp"))],
            &mut r,
        )
        .unwrap();
        s.evaluate(
            "sgp",
            None,
            &[Json::Str(":sact".into()), Json::Bool(true)],
            &mut r,
        )
        .unwrap();
        s.evaluate("run", None, &[Json::Int(10)], &mut r).unwrap();

        let out = s
            .evaluate("saved-activation-history", None, &[], &mut r)
            .unwrap();
        let Json::Arr(entries) = &out[0] else {
            panic!("saved activation history is not an array");
        };
        assert!(!entries.is_empty(), "count.lisp saves activation traces");
        for entry in entries {
            let Json::Arr(pair) = entry else {
                panic!("history entry is not an array");
            };
            assert!(matches!(pair[0], Json::Int(_)), "entry[0] = time");
            let Json::Arr(names) = &pair[1] else {
                panic!("entry[1] is not the chunk-name list");
            };
            assert!(!names.is_empty(), "entry has no chunks");
            assert!(names.iter().all(|n| matches!(n, Json::Str(_))));
        }
    }

    /// `record-history "buffer-history"` records buffer changes in the
    /// Environment's segment/row shape.
    #[test]
    fn buffer_history_records() {
        let root = fixture_root();
        if !root.is_dir() {
            return; // vendored fixtures not available
        }
        let mut s = Session::new((100, 0));
        let mut r = NoRemote;
        s.evaluate(
            "load-act-r-model",
            None,
            &[Json::Str(fixture_model("tutorial;unit1;count.lisp"))],
            &mut r,
        )
        .unwrap();
        s.evaluate(
            "record-history",
            None,
            &[Json::Str("buffer-history".into())],
            &mut r,
        )
        .unwrap();
        s.evaluate("run", None, &[Json::Int(10)], &mut r).unwrap();

        let avail = s
            .evaluate(
                "history-data-available",
                None,
                &[Json::Str("buffer-history".into())],
                &mut r,
            )
            .unwrap();
        assert_eq!(avail[0], Json::Bool(true));

        let id = s
            .evaluate(
                "start-incremental-history-data",
                None,
                &[Json::Str("buffer-history".into()), Json::Int(16000)],
                &mut r,
            )
            .unwrap()[0]
            .clone();
        let chunk = s
            .evaluate("get-incremental-history-data", None, &[id], &mut r)
            .unwrap();
        let text = chunk[0].as_str().unwrap();
        let Json::Arr(segs) = crate::json::parse(text).unwrap() else {
            panic!("buffer-history payload is not a JSON array");
        };
        assert!(!segs.is_empty(), "expected at least one segment");
        let Json::Arr(seg) = &segs[0] else {
            panic!("segment is not an array");
        };
        assert!(matches!(seg[0], Json::Int(_)), "segment[0] = time");
        let Json::Arr(rows) = &seg[1] else {
            panic!("segment[1] is not the row list");
        };
        assert!(!rows.is_empty(), "expected at least one buffer row");
        let Json::Arr(row) = &rows[0] else {
            panic!("row is not an array");
        };
        assert_eq!(row.len(), 8, "row has 8 fields");
    }

    /// `record-history "visicon-history"` records the printed visicon on each
    /// update.
    #[test]
    fn visicon_history_records() {
        use crate::engine::{DeviceSetup, DeviceText};
        let root = fixture_root();
        if !root.is_dir() {
            return; // vendored fixtures not available
        }
        let mut s = Session::new((100, 0));
        let mut r = NoRemote;
        s.set_device(DeviceSetup {
            texts: vec![DeviceText {
                at_ms: 0,
                text: "A".to_string(),
                x: 100,
                y: 100,
                run: None,
                seq: 0,
            }],
            ..Default::default()
        })
        .unwrap();
        s.evaluate(
            "load-act-r-model",
            None,
            &[Json::Str(fixture_model("tutorial;unit1;count.lisp"))],
            &mut r,
        )
        .unwrap();
        s.evaluate(
            "record-history",
            None,
            &[Json::Str("visicon-history".into())],
            &mut r,
        )
        .unwrap();
        s.evaluate("run", None, &[Json::Int(10)], &mut r).unwrap();

        let avail = s
            .evaluate(
                "history-data-available",
                None,
                &[Json::Str("visicon-history".into())],
                &mut r,
            )
            .unwrap();
        assert_eq!(avail[0], Json::Bool(true));

        let id = s
            .evaluate(
                "start-incremental-history-data",
                None,
                &[Json::Str("visicon-history".into()), Json::Int(16000)],
                &mut r,
            )
            .unwrap()[0]
            .clone();
        let chunk = s
            .evaluate("get-incremental-history-data", None, &[id], &mut r)
            .unwrap();
        let text = chunk[0].as_str().unwrap();
        let Json::Arr(entries) = crate::json::parse(text).unwrap() else {
            panic!("visicon-history payload is not a JSON array");
        };
        assert!(!entries.is_empty());
        let Json::Arr(entry) = &entries[0] else {
            panic!("entry is not an array");
        };
        assert!(matches!(entry[0], Json::Int(_)), "entry[0] = time");
        assert!(entry.len() >= 2, "entry has at least one snapshot");
    }

    #[test]
    fn audicon_history_records() {
        let root = fixture_root();
        if !root.is_dir() {
            return;
        }
        let mut s = Session::new((100, 0));
        let mut r = NoRemote;
        s.evaluate(
            "load-act-r-model",
            None,
            &[Json::Str(fixture_model("tutorial;unit1;count.lisp"))],
            &mut r,
        )
        .unwrap();
        s.evaluate(
            "record-history",
            None,
            &[Json::Str("audicon-history".into())],
            &mut r,
        )
        .unwrap();
        s.evaluate(
            "new-tone-sound",
            None,
            &[
                Json::Int(1000),
                Json::Float(0.1),
                Json::Float(0.0),
                Json::Bool(true),
            ],
            &mut r,
        )
        .unwrap();
        s.evaluate("run", None, &[Json::Int(1)], &mut r).unwrap();
        let avail = s
            .evaluate(
                "history-data-available",
                None,
                &[Json::Str("audicon-history".into())],
                &mut r,
            )
            .unwrap();
        assert_eq!(avail[0], Json::Bool(true));
        let id = s
            .evaluate(
                "start-incremental-history-data",
                None,
                &[Json::Str("audicon-history".into()), Json::Int(16000)],
                &mut r,
            )
            .unwrap()[0]
            .clone();
        let chunk = s
            .evaluate("get-incremental-history-data", None, &[id], &mut r)
            .unwrap();
        let Json::Arr(entries) = crate::json::parse(chunk[0].as_str().unwrap()).unwrap() else {
            panic!("audicon-history payload is not an array");
        };
        assert!(!entries.is_empty());
    }

    #[test]
    fn blending_history_records() {
        let root = fixture_root();
        if !root.is_dir() {
            return;
        }
        let mut s = Session::new((1, 1));
        let mut r = NoRemote;
        s.evaluate(
            "load-act-r-model",
            None,
            &[Json::Str(fixture_model(
                "extras;blending;blending-test-7.lisp",
            ))],
            &mut r,
        )
        .unwrap();
        s.evaluate(
            "record-history",
            None,
            &[Json::Str("blending-trace".into())],
            &mut r,
        )
        .unwrap();
        s.evaluate("run", None, &[Json::Int(5)], &mut r).unwrap();
        let avail = s
            .evaluate(
                "history-data-available",
                None,
                &[Json::Str("blending-trace".into())],
                &mut r,
            )
            .unwrap();
        assert_eq!(avail[0], Json::Bool(true));
        let id = s
            .evaluate(
                "start-incremental-history-data",
                None,
                &[
                    Json::Str("blending-environment-history".into()),
                    Json::Int(16000),
                ],
                &mut r,
            )
            .unwrap()[0]
            .clone();
        let chunk = s
            .evaluate("get-incremental-history-data", None, &[id], &mut r)
            .unwrap();
        let Json::Arr(records) = crate::json::parse(chunk[0].as_str().unwrap()).unwrap() else {
            panic!("blending history payload is not an array");
        };
        let Json::Arr(first) = &records[0] else {
            panic!("blending record is not an array");
        };
        assert_eq!(first.len(), 5);
        assert!(first[1].as_str().is_some_and(|s| !s.is_empty()));
        assert!(first[2].as_str().is_some_and(|s| !s.is_empty()));
        let Json::Arr(chunks) = &first[3] else {
            panic!("blending chunks are not an array");
        };
        assert!(!chunks.is_empty());
        let trace = first[4].as_str().expect("blending trace");
        assert!(trace.contains("Finding blended value for slot"), "{trace}");
        assert!(trace.contains(" Final result:"), "{trace}");
        assert!(
            trace.contains("This is the definition of the blended chunk"),
            "{trace}"
        );
    }

    #[test]
    fn history_save_load_uses_the_lisp_envelope() {
        let root = fixture_root();
        if !root.is_dir() {
            return;
        }
        let mut s = Session::new((100, 0));
        let mut r = NoRemote;
        s.evaluate(
            "load-act-r-model",
            None,
            &[Json::Str(fixture_model("tutorial;unit1;count.lisp"))],
            &mut r,
        )
        .unwrap();
        s.evaluate(
            "record-history",
            None,
            &[Json::Str("trace-history".into())],
            &mut r,
        )
        .unwrap();
        s.evaluate("run", None, &[Json::Int(10)], &mut r).unwrap();
        let _ = s.take_trace();
        let path = std::env::temp_dir().join(format!(
            "actr-history-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let file = path.to_string_lossy().into_owned();
        let saved = s
            .evaluate(
                "save-history-data",
                None,
                &[
                    Json::Str("trace-history".into()),
                    Json::Str(file.clone()),
                    Json::Str("round trip".into()),
                ],
                &mut r,
            )
            .unwrap();
        assert_eq!(saved[0], Json::Bool(true));
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"comment\":\"round trip\""), "{text}");
        let id = s
            .evaluate(
                "start-incremental-history-data",
                None,
                &[
                    Json::Str("trace-history".into()),
                    Json::Int(16000),
                    Json::Str(file),
                ],
                &mut r,
            )
            .unwrap()[0]
            .clone();
        let comment = s
            .evaluate("get-incremental-history-data", None, &[id.clone()], &mut r)
            .unwrap();
        assert_eq!(comment[0].as_str(), Some("\"round trip\""));
        let data = s
            .evaluate("get-incremental-history-data", None, &[id], &mut r)
            .unwrap();
        let Json::Arr(records) = crate::json::parse(data[0].as_str().unwrap()).unwrap() else {
            panic!("saved trace data is not an array");
        };
        assert!(!records.is_empty());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn trace_history_save_filters_detail_and_time() {
        let root = fixture_root();
        if !root.is_dir() {
            return;
        }
        let mut s = Session::new((100, 0));
        let mut r = NoRemote;
        s.evaluate(
            "load-act-r-model",
            None,
            &[Json::Str(fixture_model("tutorial;unit1;count.lisp"))],
            &mut r,
        )
        .unwrap();
        s.evaluate(
            "record-history",
            None,
            &[Json::Str("trace-history".into())],
            &mut r,
        )
        .unwrap();
        s.evaluate("run", None, &[Json::Int(10)], &mut r).unwrap();
        let _ = s.take_trace();
        let path = std::env::temp_dir().join(format!(
            "actr-trace-filter-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let file = path.to_string_lossy().into_owned();
        let saved = s
            .evaluate(
                "save-history-data",
                None,
                &[
                    Json::Str("trace-history".into()),
                    Json::Str(file),
                    Json::Str("filtered".into()),
                    Json::Float(0.0),
                    Json::Float(10.0),
                    Json::Str("low".into()),
                ],
                &mut r,
            )
            .unwrap();
        assert_eq!(saved[0], Json::Bool(true));
        let Json::Obj(envelope) =
            crate::json::parse(&std::fs::read_to_string(&path).unwrap()).unwrap()
        else {
            panic!("saved history is not an object");
        };
        let data = envelope
            .iter()
            .find(|(k, _)| k == "data")
            .map(|(_, v)| v)
            .expect("history data");
        let Json::Arr(records) = data else {
            panic!("history data is not an array");
        };
        assert!(!records.is_empty());
        for rec in records {
            let Json::Arr(fields) = rec else {
                panic!("trace record is not an array");
            };
            assert_eq!(fields[1].as_str(), Some("low"));
        }
        let _ = std::fs::remove_file(path);
    }

    /// `record-history "buffer-trace"` + a buffer name records the buffer
    /// timeline in the Environment's summary shape.
    #[test]
    fn buffer_trace_records() {
        let root = fixture_root();
        if !root.is_dir() {
            return; // vendored fixtures not available
        }
        let mut s = Session::new((100, 0));
        let mut r = NoRemote;
        s.evaluate(
            "load-act-r-model",
            None,
            &[Json::Str(fixture_model("tutorial;unit1;count.lisp"))],
            &mut r,
        )
        .unwrap();
        s.evaluate(
            "record-history",
            None,
            &[Json::Str("buffer-trace".into())],
            &mut r,
        )
        .unwrap();
        s.evaluate("record-history", None, &[Json::Str("goal".into())], &mut r)
            .unwrap();
        s.evaluate("run", None, &[Json::Int(10)], &mut r).unwrap();

        let avail = s
            .evaluate(
                "history-data-available",
                None,
                &[Json::Str("buffer-trace".into())],
                &mut r,
            )
            .unwrap();
        assert_eq!(avail[0], Json::Bool(true));

        let id = s
            .evaluate(
                "start-incremental-history-data",
                None,
                &[Json::Str("buffer-trace".into()), Json::Int(16000)],
                &mut r,
            )
            .unwrap()[0]
            .clone();
        let chunk = s
            .evaluate("get-incremental-history-data", None, &[id], &mut r)
            .unwrap();
        let text = chunk[0].as_str().unwrap();
        let Json::Arr(records) = crate::json::parse(text).unwrap() else {
            panic!("buffer-trace payload is not a JSON array");
        };
        assert!(!records.is_empty());
        let Json::Arr(rec) = &records[0] else {
            panic!("record is not an array");
        };
        assert!(matches!(rec[0], Json::Int(_)), "record[0] = time");
        let Json::Arr(rows) = &rec[1] else {
            panic!("record[1] is not the summary list");
        };
        let Json::Arr(row) = &rows[0] else {
            panic!("summary is not an array");
        };
        assert_eq!(row.len(), 11, "summary has 11 fields");
        assert_eq!(row[0].as_str(), Some("GOAL"));
    }

    /// The graphic traces are processors over `buffer-trace`.
    #[test]
    fn graphic_trace_processes_buffer_trace() {
        let root = fixture_root();
        if !root.is_dir() {
            return; // vendored fixtures not available
        }
        let mut s = Session::new((100, 0));
        let mut r = NoRemote;
        s.evaluate(
            "load-act-r-model",
            None,
            &[Json::Str(fixture_model("tutorial;unit1;count.lisp"))],
            &mut r,
        )
        .unwrap();
        s.evaluate(
            "record-history",
            None,
            &[Json::Str("buffer-trace".into())],
            &mut r,
        )
        .unwrap();
        s.evaluate("record-history", None, &[Json::Str("goal".into())], &mut r)
            .unwrap();
        s.evaluate("run", None, &[Json::Int(10)], &mut r).unwrap();

        let id = s
            .evaluate(
                "start-incremental-history-data",
                None,
                &[
                    Json::Str("horizontal-graphic-trace".into()),
                    Json::Int(16000),
                ],
                &mut r,
            )
            .unwrap()[0]
            .clone();
        assert!(matches!(id, Json::Int(_)), "expected an id, got {id:?}");
        let chunk = s
            .evaluate("get-incremental-history-data", None, &[id], &mut r)
            .unwrap();
        let text = chunk[0].as_str().unwrap();
        let Json::Arr(items) = crate::json::parse(text).unwrap() else {
            panic!("graphic-trace payload is not a JSON array");
        };
        assert!(!items.is_empty());
        let Json::Arr(first) = &items[0] else {
            panic!("item is not an array");
        };
        assert_eq!(first[0].as_str(), Some("size"));
        assert!(items.iter().any(|i| matches!(i, Json::Arr(f)
            if matches!(f[0].as_str(), Some("label") | Some("rectangle")))));
    }

    /// `record-history "production-history"` records conflict resolutions, and
    /// the `production-grid` processor reduces them per production.
    #[test]
    fn production_history_records() {
        let root = fixture_root();
        if !root.is_dir() {
            return; // vendored fixtures not available
        }
        let mut s = Session::new((100, 0));
        let mut r = NoRemote;
        s.evaluate(
            "load-act-r-model",
            None,
            &[Json::Str(fixture_model("tutorial;unit1;count.lisp"))],
            &mut r,
        )
        .unwrap();
        s.evaluate(
            "record-history",
            None,
            &[Json::Str("production-history".into())],
            &mut r,
        )
        .unwrap();
        s.evaluate("run", None, &[Json::Int(10)], &mut r).unwrap();

        let fetch = |s: &mut Session, r: &mut NoRemote, name: &str| -> Json {
            let id = s
                .evaluate(
                    "start-incremental-history-data",
                    None,
                    &[Json::Str(name.into()), Json::Int(16000)],
                    r,
                )
                .unwrap()[0]
                .clone();
            let chunk = s
                .evaluate("get-incremental-history-data", None, &[id], r)
                .unwrap();
            crate::json::parse(chunk[0].as_str().unwrap()).unwrap()
        };

        let avail = s
            .evaluate(
                "history-data-available",
                None,
                &[Json::Str("production-history".into())],
                &mut r,
            )
            .unwrap();
        assert_eq!(avail[0], Json::Bool(true));

        let Json::Arr(recs) = fetch(&mut s, &mut r, "production-history") else {
            panic!("production-history payload is not a JSON array");
        };
        // The info summary is first.
        let Json::Arr(info) = &recs[0] else {
            panic!("first record is not an array");
        };
        assert_eq!(info[1].as_str(), Some("info"));
        // A conflict-resolution record with the info field.
        let conflict = recs
            .iter()
            .find(|x| matches!(x, Json::Arr(f) if f.get(1).and_then(|y| y.as_str()) == Some("conflict-resolution")));
        assert!(conflict.is_some(), "expected a conflict-resolution record");

        // production-grid: info summary then a transformed conflict record.
        let Json::Arr(grid) = fetch(&mut s, &mut r, "production-grid") else {
            panic!("production-grid payload is not an JSON array");
        };
        assert!(matches!(grid.first(), Some(Json::Arr(f)) if f[1].as_str() == Some("info")));
        assert!(grid.iter().any(|x| matches!(x, Json::Arr(f)
            if f.get(1).and_then(|y| y.as_str()) == Some("conflict-resolution"))));
    }

    /// `step-once` executes one event without a stop terminator.
    #[test]
    fn single_step_executes_one_event() {
        let root = fixture_root();
        if !root.is_dir() {
            return; // vendored fixtures not available
        }
        let mut s = Session::new((100, 0));
        let mut r = NoRemote;
        s.evaluate(
            "load-act-r-model",
            None,
            &[Json::Str(fixture_model("tutorial;unit1;count.lisp"))],
            &mut r,
        )
        .unwrap();
        let mut steps = 0;
        for _ in 0..5 {
            let b = s.evaluate("step-once", None, &[], &mut r).unwrap();
            if b[0] == Json::Bool(false) {
                break;
            }
            steps += 1;
        }
        assert!(steps >= 1, "expected to step at least one event");
        let trace = s.take_trace();
        assert!(!trace.is_empty(), "stepping should produce trace");
        assert!(
            !trace.iter().any(|l| l.contains("Stopped because")),
            "single-step must not emit a stop terminator"
        );
    }

    /// The BOLD predictions are processors over `buffer-trace`.
    #[test]
    fn bold_prediction_processes_buffer_trace() {
        let root = fixture_root();
        if !root.is_dir() {
            return; // vendored fixtures not available
        }
        let mut s = Session::new((100, 0));
        let mut r = NoRemote;
        s.evaluate(
            "load-act-r-model",
            None,
            &[Json::Str(fixture_model("tutorial;unit1;count.lisp"))],
            &mut r,
        )
        .unwrap();
        s.evaluate(
            "record-history",
            None,
            &[Json::Str("buffer-trace".into())],
            &mut r,
        )
        .unwrap();
        s.evaluate("record-history", None, &[Json::Str("goal".into())], &mut r)
            .unwrap();
        s.evaluate("run", None, &[Json::Int(10)], &mut r).unwrap();

        let id = s
            .evaluate(
                "start-incremental-history-data",
                None,
                &[
                    Json::Str("bold-prediction-with-time".into()),
                    Json::Int(16000),
                ],
                &mut r,
            )
            .unwrap()[0]
            .clone();
        assert!(matches!(id, Json::Int(_)), "expected an id, got {id:?}");
        let chunk = s
            .evaluate("get-incremental-history-data", None, &[id], &mut r)
            .unwrap();
        let Json::Arr(items) = crate::json::parse(chunk[0].as_str().unwrap()).unwrap() else {
            panic!("bold payload is not a JSON array");
        };
        assert!(items.len() >= 2, "expected a time header + a buffer row");
        let Json::Arr(header) = &items[0] else {
            panic!("time header is not an array");
        };
        assert_eq!(header[0].as_str(), Some("time"));
        for row in &items[1..] {
            let Json::Arr(row) = row else {
                panic!("BOLD buffer row is not an array");
            };
            assert!(row[0].as_str().is_some_and(|s| !s.is_empty()));
            assert_eq!(row.len(), header.len());
            assert!(row[1..].iter().all(|v| v.as_f64().is_some()));
        }
    }

    /// `production-graph` returns `[nodes, edges]` from production-history.
    #[test]
    fn production_graph_command() {
        let root = fixture_root();
        if !root.is_dir() {
            return; // vendored fixtures not available
        }
        let mut s = Session::new((100, 0));
        let mut r = NoRemote;
        s.evaluate(
            "load-act-r-model",
            None,
            &[Json::Str(fixture_model("tutorial;unit1;count.lisp"))],
            &mut r,
        )
        .unwrap();
        s.evaluate(
            "record-history",
            None,
            &[Json::Str("production-history".into())],
            &mut r,
        )
        .unwrap();
        s.evaluate("run", None, &[Json::Int(10)], &mut r).unwrap();
        let v = s.evaluate("production-graph", None, &[], &mut r).unwrap();
        let Json::Arr(parts) = &v[0] else {
            panic!("production-graph result is not an array");
        };
        let Json::Arr(nodes) = &parts[0] else {
            panic!("nodes are not an array");
        };
        assert!(!nodes.is_empty());
        assert!(matches!(parts.get(1), Some(Json::Arr(_))));
        for command in [
            "production-graph-all",
            "production-graph-freq",
            "production-graph-cycles",
            "production-graph-u-cycles",
            "production-graph-runs",
            "production-graph-u-runs",
            "production-graph-utility",
        ] {
            let v = s.evaluate(command, None, &[], &mut r).unwrap();
            let data = &v[0];
            assert!(data.get("nodes").is_some(), "{command}");
            assert!(data.get("edges").is_some(), "{command}");
            assert!(data.get("pages").is_some(), "{command}");
        }
    }

    /// The same production graphs are exposed as history processors, in the
    /// canvas-item shape the native Environment parses for every backend.
    #[test]
    fn production_graph_history_processors() {
        let root = fixture_root();
        if !root.is_dir() {
            return; // vendored fixtures not available
        }
        let mut s = Session::new((100, 0));
        let mut r = NoRemote;
        s.evaluate(
            "load-act-r-model",
            None,
            &[Json::Str(fixture_model("tutorial;unit1;count.lisp"))],
            &mut r,
        )
        .unwrap();
        s.evaluate(
            "record-history",
            None,
            &[Json::Str("production-history".into())],
            &mut r,
        )
        .unwrap();
        s.evaluate("run", None, &[Json::Int(10)], &mut r).unwrap();

        for command in [
            "production-graph-all",
            "production-graph-freq",
            "production-graph-cycles",
            "production-graph-u-cycles",
            "production-graph-runs",
            "production-graph-u-runs",
            "production-graph-utility",
        ] {
            let id = s
                .evaluate(
                    "start-incremental-history-data",
                    None,
                    &[Json::Str(command.into()), Json::Int(16000)],
                    &mut r,
                )
                .unwrap()[0]
                .clone();
            let Json::Int(id) = id else {
                panic!("{command}: no history id");
            };
            let chunk = s
                .evaluate(
                    "get-incremental-history-data",
                    None,
                    &[Json::Int(id)],
                    &mut r,
                )
                .unwrap();
            let text = chunk[0].as_str().unwrap();
            let Json::Arr(records) = crate::json::parse(text).unwrap() else {
                panic!("{command}: payload is not an array");
            };
            let has_kind = |kind: &str| {
                records.iter().any(|record| match record {
                    Json::Arr(fields) => {
                        fields.first().and_then(Json::as_str) == Some(kind)
                            || fields.iter().any(|item| {
                                matches!(item, Json::Arr(inner)
                                    if inner.first().and_then(Json::as_str) == Some(kind))
                            })
                    }
                    _ => false,
                })
            };
            assert!(has_kind("label"), "{command}: no label records");
            assert!(has_kind("link"), "{command}: no link records");
            assert!(has_kind("size"), "{command}: no size record");
            let mut labels_have_coords = false;
            let mut links_have_points = false;
            let mut rows = Vec::new();
            for record in &records {
                let Json::Arr(fields) = record else { continue };
                if matches!(fields.first(), Some(Json::Arr(_))) {
                    rows.extend(fields.iter());
                } else {
                    rows.push(record);
                }
            }
            for record in rows {
                let Json::Arr(fields) = record else { continue };
                match fields.first().and_then(Json::as_str) {
                    Some("label") => {
                        if fields.get(6).and_then(Json::as_f64).unwrap_or(0.0) > 0.0 {
                            labels_have_coords = true;
                        }
                    }
                    Some("link") => {
                        if matches!(fields.get(6), Some(Json::Arr(points)) if !points.is_empty()) {
                            links_have_points = true;
                        }
                    }
                    _ => {}
                }
            }
            assert!(
                labels_have_coords,
                "{command}: label records have no coordinates"
            );
            assert!(
                links_have_points,
                "{command}: link records have no point list"
            );
        }
    }

    /// The Environment viewer commands return the model's productions,
    /// buffers and DM chunks.
    #[test]
    fn environment_viewer_commands() {
        let root = fixture_root();
        if !root.is_dir() {
            return; // vendored fixtures not available
        }
        let mut s = Session::new((100, 0));
        let mut remote = NoRemote;
        s.evaluate(
            "load-act-r-model",
            None,
            &[Json::Str(fixture_model("tutorial;unit1;count.lisp"))],
            &mut remote,
        )
        .unwrap();

        fn names(v: &[Json]) -> Vec<String> {
            match v.first() {
                Some(Json::Arr(a)) => a
                    .iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect(),
                _ => Vec::new(),
            }
        }

        let version = s.evaluate("act-r-version", None, &[], &mut remote).unwrap();
        assert!(matches!(version.first(), Some(Json::Str(_))));

        let prods = s
            .evaluate("all-productions", None, &[], &mut remote)
            .unwrap();
        assert!(!names(&prods).is_empty(), "expected productions");

        let buffers = s.evaluate("buffers", None, &[], &mut remote).unwrap();
        assert!(names(&buffers).iter().any(|b| b == "GOAL"));

        let chunks = s.evaluate("chunks", None, &[], &mut remote).unwrap();
        assert!(!names(&chunks).is_empty(), "count.lisp has add-dm chunks");

        // `_none_` (no filter) returns every DM chunk, in the same order.
        let all = s
            .evaluate(
                "filter-dm-chunks",
                None,
                &[Json::Str("_none_".into())],
                &mut remote,
            )
            .unwrap();
        assert_eq!(names(&all), names(&chunks));

        // A slot filter the model cannot satisfy returns nothing.
        let none = s
            .evaluate(
                "filter-dm-chunks",
                None,
                &[Json::Str("NO-SUCH-SLOT".into())],
                &mut remote,
            )
            .unwrap();
        assert!(names(&none).is_empty());

        // Parameter viewer: modules, their parameters, and a value read-out.
        let modules = s
            .evaluate("modules-with-parameters", None, &[], &mut remote)
            .unwrap();
        assert!(names(&modules).iter().any(|m| m == "declarative"));
        let params = s
            .evaluate(
                "modules-parameters",
                None,
                &[Json::Str("declarative".into())],
                &mut remote,
            )
            .unwrap();
        assert!(names(&params).iter().any(|p| p == ":RT"));
        let detail = s
            .evaluate(
                "printed-parameter-details",
                None,
                &[Json::Str(":RT".into())],
                &mut remote,
            )
            .unwrap();
        assert!(matches!(detail.first(), Some(Json::Str(s)) if s.starts_with(":RT ")));

        let modules = s
            .evaluate("sorted-module-names", None, &[], &mut remote)
            .unwrap();
        assert!(
            names(&modules).iter().any(|m| m == "BLENDING"),
            "blending module missing: {modules:?}"
        );

        let chunk = names(&chunks).first().cloned().unwrap_or_default();
        let dm_detail = s
            .evaluate(
                "dm-chunk-details",
                None,
                &[Json::Str(chunk.clone())],
                &mut remote,
            )
            .unwrap();
        assert!(
            matches!(dm_detail.first(), Some(Json::Str(s)) if s.contains("Declarative parameters") && s.contains(&chunk)),
            "DM detail omitted sdp or chunk: {dm_detail:?}"
        );

        let prod = names(&prods).first().cloned().unwrap_or_default();
        let prod_detail = s
            .evaluate(
                "production-details",
                None,
                &[Json::Str(prod.clone())],
                &mut remote,
            )
            .unwrap();
        assert!(
            matches!(prod_detail.first(), Some(Json::Str(s)) if s.contains("Parameters for production") && s.contains(&prod)),
            "production detail omitted spp or text: {prod_detail:?}"
        );
    }

    #[test]
    fn runtime_define_chunks_does_not_replay_multi_model_trace() {
        if !fixture_root().is_dir() {
            return;
        }
        let mut s = Session::new((100, 0));
        let mut remote = NoRemote;
        s.evaluate(
            "load-act-r-model",
            None,
            &[Json::Str(multi_model_fixture())],
            &mut remote,
        )
        .unwrap();
        s.evaluate("run", None, &[Json::Int(1)], &mut remote)
            .unwrap();
        let before = s.take_trace();
        assert!(!before.is_empty(), "multi-model run produced no trace");
        assert!(before.iter().any(|line| line.contains(" COUNT ")));

        s.evaluate(
            "define-chunks",
            Some("COUNT"),
            &[Json::Arr(vec![
                Json::Str("RUNTIME-CHUNK".into()),
                Json::Str("ISA".into()),
                Json::Str("CHUNK".into()),
            ])],
            &mut remote,
        )
        .unwrap();
        let after = s.take_trace();
        assert!(
            after.is_empty(),
            "define-chunks replayed the run trace: {after:?}"
        );
        let chunk_p = s
            .evaluate(
                "chunk-p",
                Some("COUNT"),
                &[Json::Str("RUNTIME-CHUNK".into())],
                &mut remote,
            )
            .unwrap();
        assert_eq!(chunk_p[0], Json::Bool(true));
    }

    #[test]
    fn loading_a_second_model_without_clear_all_does_not_replay_run_trace() {
        let mut s = Session::new((100, 0));
        let mut r = NoRemote;
        // `load_source` does not execute a top-level `(clear-all)`, so this is
        // the plain append path a model-addition takes.
        s.load_source(
            r#"
(define-model first-model
  (sgp :v t)
  (chunk-type goal state)
  (add-dm (start isa goal state 0))
  (goal-focus start))
"#,
        )
        .unwrap();
        s.evaluate("run", None, &[Json::Int(1)], &mut r).unwrap();
        let run_trace = s.take_trace();
        assert!(!run_trace.is_empty(), "run produced no trace");

        s.load_source(
            r#"
(define-model second-model
  (sgp :v t)
  (chunk-type goal state)
  (add-dm (start isa goal state 0))
  (goal-focus start))
"#,
        )
        .unwrap();
        let load_trace = s.take_trace();
        assert!(
            load_trace
                .iter()
                .all(|line| !line.contains("Stopped because")),
            "adding a model replayed the run trace: {load_trace:?}"
        );
    }

    #[test]
    fn loading_a_clear_all_file_replaces_models_and_drops_the_run_trace() {
        if !fixture_root().is_dir() {
            return;
        }
        let mut s = Session::new((100, 0));
        let mut r = NoRemote;
        s.evaluate(
            "load-act-r-model",
            None,
            &[Json::Str(fixture_model("tutorial;unit1;addition.lisp"))],
            &mut r,
        )
        .unwrap();
        let _ = s.take_trace();
        s.evaluate("run", None, &[Json::Int(1)], &mut r).unwrap();
        let run_trace = s.take_trace();
        assert!(!run_trace.is_empty(), "run produced no trace");

        s.evaluate(
            "load-act-r-model",
            None,
            &[Json::Str(fixture_model("tutorial;unit1;count.lisp"))],
            &mut r,
        )
        .unwrap();
        assert_eq!(
            s.evaluate("mp-models", None, &[], &mut r).unwrap(),
            vec![Json::Arr(vec![Json::Str("COUNT".into())])]
        );
        let load_trace = s.take_trace();
        assert!(
            load_trace
                .iter()
                .all(|line| !line.contains("Stopped because")),
            "loading count.lisp replayed the addition run trace: {load_trace:?}"
        );
    }

    #[test]
    fn multi_model_run_interleaves_and_switches_viewers() {
        let root = fixture_root();
        if !root.is_dir() {
            return;
        }
        let mut s = Session::new((100, 0));
        let mut r = NoRemote;
        s.evaluate(
            "load-act-r-model",
            None,
            &[Json::Str(multi_model_fixture())],
            &mut r,
        )
        .unwrap();
        s.evaluate("run", None, &[Json::Int(2)], &mut r).unwrap();
        let trace = s.take_trace();
        assert!(
            trace.iter().any(|l| l.contains("COUNT")),
            "count model missing from multi trace"
        );
        assert!(
            trace.iter().any(|l| l.contains("ADDITION")),
            "addition model missing from multi trace"
        );

        let count_prods = s
            .evaluate("all-productions", Some("COUNT"), &[], &mut r)
            .unwrap();
        let addition_prods = s
            .evaluate("all-productions", Some("ADDITION"), &[], &mut r)
            .unwrap();
        assert!(matches!(count_prods.first(), Some(Json::Arr(a)) if !a.is_empty()));
        assert!(matches!(addition_prods.first(), Some(Json::Arr(a)) if !a.is_empty()));
        let count_chunks = s
            .evaluate(
                "filter-dm-chunks",
                Some("COUNT"),
                &[Json::Str("_none_".into())],
                &mut r,
            )
            .unwrap();
        let addition_chunks = s
            .evaluate(
                "filter-dm-chunks",
                Some("ADDITION"),
                &[Json::Str("_none_".into())],
                &mut r,
            )
            .unwrap();
        assert_ne!(count_chunks, addition_chunks);
        s.evaluate("reset", None, &[], &mut r).unwrap();
        s.evaluate(
            "record-history",
            Some("COUNT"),
            &[Json::Str("retrieval-history".into())],
            &mut r,
        )
        .unwrap();
        s.evaluate("run", None, &[Json::Int(2)], &mut r).unwrap();
        let count_history = s
            .evaluate(
                "history-data-available",
                Some("COUNT"),
                &[Json::Str("retrieval-history".into())],
                &mut r,
            )
            .unwrap();
        let addition_history = s
            .evaluate(
                "history-data-available",
                Some("ADDITION"),
                &[Json::Str("retrieval-history".into())],
                &mut r,
            )
            .unwrap();
        assert_eq!(count_history[0], Json::Bool(true));
        assert!(
            addition_history.is_empty(),
            "no-data must be an empty result"
        );
        assert_eq!(
            s.evaluate("current-model", None, &[], &mut r).unwrap(),
            vec![Json::Str("ADDITION".into())]
        );
    }

    #[test]
    fn multi_model_honors_per_model_trace_and_parameter_types() {
        let mut s = Session::new((100, 0));
        let mut r = NoRemote;
        s.load_source(
            r#"
(define-model trace-a
  (sgp :v t :seed (101 0))
  (chunk-type goal state)
  (add-dm (start isa goal state 0))
  (goal-focus start))
(define-model trace-b
  (sgp :v nil :seed (202 0))
  (chunk-type goal state)
  (add-dm (start isa goal state 0))
  (goal-focus start))
"#,
        )
        .unwrap();
        s.evaluate("run", None, &[Json::Float(0.1)], &mut r)
            .unwrap();
        let trace = s.take_trace();
        assert!(
            trace.iter().any(|line| line.contains("TRACE-A")),
            "trace-on model missing: {trace:?}"
        );
        assert!(
            !trace.iter().any(|line| line.contains("TRACE-B")),
            "trace-off model leaked into the trace: {trace:?}"
        );

        let seed = s
            .evaluate(
                "get-parameter-value",
                Some("TRACE-A"),
                &[Json::Str(":seed".into())],
                &mut r,
            )
            .unwrap();
        assert_eq!(seed, vec![Json::Arr(vec![Json::Int(101), Json::Int(0)])]);
        let v = s
            .evaluate(
                "get-parameter-value",
                Some("TRACE-B"),
                &[Json::Str(":v".into())],
                &mut r,
            )
            .unwrap();
        assert_eq!(v, vec![Json::Null]);
    }

    #[test]
    fn load_source_installs_task_defuns_before_model_load() {
        let mut s = Session::new((100, 0));
        s.load_source(
            r#"
(defun web-number-sims (a b)
  (if (and (numberp a) (numberp b))
      (- (/ (abs (- a b)) (max a b)))
      nil))
(define-model web-sim-test
  (sgp :v nil :sim-hook "web-number-sims"))
"#,
        )
        .unwrap();
        assert!(s.user_fns.contains_key("WEB-NUMBER-SIMS"));
    }

    #[test]
    fn session_ppm_hook_applies_to_loaded_model() {
        use crate::engine::PpmHookRow;
        let root = fixture_root();
        if !root.is_dir() {
            return;
        }
        let mut s = Session::new((100, 0));
        let mut remote = NoRemote;
        s.evaluate(
            "load-act-r-model",
            None,
            &[Json::Str(fixture_model("test-models;models;test-ppm.lisp"))],
            &mut remote,
        )
        .unwrap();
        s.evaluate("reset", None, &[], &mut remote).unwrap();
        s.evaluate(
            "sgp",
            None,
            &[Json::Str(":PPM".into()), Json::Int(1)],
            &mut remote,
        )
        .unwrap();
        s.evaluate(
            "sgp",
            None,
            &[
                Json::Str(":PPM-HOOK".into()),
                Json::Str("SHOW-PPM-VALUES".into()),
            ],
            &mut remote,
        )
        .unwrap();

        let ppm = s
            .evaluate(
                "get-parameter-value",
                None,
                &[Json::Str(":PPM".into())],
                &mut remote,
            )
            .unwrap();
        assert_eq!(ppm[0], Json::Str("1".into()));
        let hook = s
            .evaluate(
                "get-parameter-value",
                None,
                &[Json::Str(":PPM-HOOK".into())],
                &mut remote,
            )
            .unwrap();
        assert_eq!(hook[0], Json::Str("SHOW-PPM-VALUES".into()));

        let calls = Rc::new(RefCell::new(Vec::new()));
        let recorded = calls.clone();
        s.set_ppm_hook(Some(Rc::new(
            move |production: &str, rows: &[PpmHookRow]| {
                recorded
                    .borrow_mut()
                    .push((production.to_string(), rows.len()));
                Some(-0.42)
            },
        )));

        s.evaluate("run", None, &[Json::Int(10)], &mut remote)
            .unwrap();

        let calls = calls.borrow();
        assert!(!calls.is_empty(), "session ppm hook was not called");
        assert_eq!(calls[0].0, "CONSTANT-SLOT-TEST");
        assert_eq!(calls[0].1, 1);
    }

    #[test]
    fn multi_buffer_goal_chunks_are_exposed() {
        let root = fixture_root();
        if !root.is_dir() {
            return;
        }
        let mut s = Session::new((100, 0));
        let mut remote = NoRemote;
        s.evaluate(
            "load-act-r-model",
            None,
            &[Json::Str(fixture_model("extras;threads;sample.lisp"))],
            &mut remote,
        )
        .unwrap();
        let multi = s
            .evaluate(
                "multi-buffer-p",
                None,
                &[Json::Str("GOAL".into())],
                &mut remote,
            )
            .unwrap();
        assert_eq!(multi[0], Json::Bool(true));
        let chunks = s
            .evaluate(
                "get-m-buffer-chunks",
                None,
                &[Json::Str("GOAL".into())],
                &mut remote,
            )
            .unwrap();
        assert!(matches!(chunks.first(), Some(Json::Arr(a)) if !a.is_empty()));
    }

    #[test]
    fn pdisable_and_penable_toggle_productions() {
        let root = fixture_root();
        if !root.is_dir() {
            return; // vendored fixtures not available
        }
        let mut s = Session::new((100, 0));
        let mut remote = NoRemote;
        s.evaluate(
            "load-act-r-model",
            None,
            &[Json::Str(fixture_model("tutorial;unit1;count.lisp"))],
            &mut remote,
        )
        .unwrap();
        assert!(s.has_command("pdisable") && s.has_command("penable"));

        // Disabling a named production suppresses it (but not the others).
        s.evaluate(
            "pdisable",
            None,
            &[Json::Str("increment".into())],
            &mut remote,
        )
        .unwrap();
        s.evaluate("run", None, &[Json::Int(1)], &mut remote)
            .unwrap();
        let trace = s.take_trace();
        assert!(
            trace.iter().any(|l| l.contains("PRODUCTION-FIRED START")),
            "the enabled production did not fire: {trace:?}"
        );
        assert!(
            !trace
                .iter()
                .any(|l| l.contains("PRODUCTION-FIRED INCREMENT")),
            "the disabled production fired: {trace:?}"
        );

        // Re-enabling it (after a reset) lets it fire again.
        s.evaluate(
            "penable",
            None,
            &[Json::Str("increment".into())],
            &mut remote,
        )
        .unwrap();
        s.evaluate("reset", None, &[], &mut remote).unwrap();
        s.evaluate("run", None, &[Json::Int(1)], &mut remote)
            .unwrap();
        let trace = s.take_trace();
        assert!(
            trace
                .iter()
                .any(|l| l.contains("PRODUCTION-FIRED INCREMENT")),
            "the re-enabled production did not fire: {trace:?}"
        );
    }

    #[test]
    fn pp_prints_production_text() {
        let root = fixture_root();
        if !root.is_dir() {
            return; // vendored fixtures not available
        }
        let mut s = Session::new((100, 0));
        let mut remote = NoRemote;
        s.evaluate(
            "load-act-r-model",
            None,
            &[Json::Str(fixture_model(
                "test-models;models;safe-queries.lisp",
            ))],
            &mut remote,
        )
        .unwrap();
        let _ = s.take_trace();
        s.evaluate("pp", None, &[], &mut remote).unwrap();
        let got = s.take_trace();

        // `safe-queries.ref` records two `(pp)` blocks; the first is the plain
        // definition order, which is what a fresh `pp` prints.
        let ref_txt = std::fs::read_to_string(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("tests")
                .join("cases")
                .join("safe-queries.ref"),
        )
        .expect("safe-queries.ref");
        let norm = |lines: Vec<String>| -> Vec<String> {
            lines
                .into_iter()
                .map(|l| l.trim().to_lowercase())
                .filter(|l| !l.is_empty() && !l.starts_with("#|"))
                .collect()
        };
        let expected = norm(ref_txt.lines().take(47).map(str::to_string).collect());
        assert_eq!(norm(got), expected, "pp output mismatch");
    }

    /// A remote client that records the commands it is asked to run.
    #[derive(Default)]
    struct Collecting {
        lines: Vec<String>,
    }
    impl Remote for Collecting {
        fn call(
            &mut self,
            name: &str,
            _m: Option<&str>,
            args: Vec<Json>,
        ) -> Result<Vec<Json>, String> {
            if name == "sink" {
                if let Some(s) = args.first().and_then(|a| a.as_str()) {
                    self.lines.push(s.to_string());
                }
            }
            Ok(vec![Json::Null])
        }
    }

    #[test]
    fn removing_a_connection_drops_its_commands_and_monitors() {
        let mut s = Session::new((100, 0));
        s.add_remote("sink", None, Some("connection-1".into()));
        s.add_monitor("model-trace", "sink", MonitorWhen::Simple);
        assert!(s.has_command("sink"));
        assert_eq!(
            s.simple_monitors("model-trace"),
            vec![("sink".to_string(), true)]
        );

        s.remove_connection("connection-1");
        assert!(!s.has_command("sink"));
        assert!(s.simple_monitors("model-trace").is_empty());
    }

    fn loaded_guard_model(s: &mut Session) {
        s.load_source("(define-model guard-model)").unwrap();
    }

    fn builtin_owner(s: &Session, name: &str) -> bool {
        matches!(
            s.commands().get(name).map(|c| &c.owner),
            Some(Owner::Builtin)
        )
    }

    #[test]
    fn removing_an_overridable_builtin_hides_it_until_restored() {
        let mut s = Session::new((100, 0));
        let doc = s.command_doc("add-dm").unwrap();
        assert!(builtin_owner(&s, "add-dm"));

        s.remove_checked("add-dm").unwrap();

        assert!(!s.has_command("add-dm"));
        assert!(s.command_doc("add-dm").is_none());
        assert!(matches!(
            s.removed_builtins.get("add-dm").map(|c| &c.owner),
            Some(Owner::Builtin)
        ));
        assert_eq!(s.removed_builtins["add-dm"].doc, doc);
    }

    #[test]
    fn removing_a_non_overridable_builtin_is_rejected() {
        let mut s = Session::new((100, 0));
        let error = s.remove_checked("run").unwrap_err();
        assert!(error.contains("cannot be removed or replaced"), "{error}");
        assert!(builtin_owner(&s, "run"));
    }

    #[test]
    fn removing_an_overridable_builtin_with_a_model_loaded_is_rejected() {
        let mut s = Session::new((100, 0));
        loaded_guard_model(&mut s);
        let error = s.remove_checked("goal-focus").unwrap_err();
        assert!(error.contains("model is loaded"), "{error}");
        assert!(builtin_owner(&s, "goal-focus"));
    }

    #[test]
    fn adding_over_a_builtin_requires_removal_first() {
        let mut s = Session::new((100, 0));
        let error = s
            .add_remote_checked("goal-focus", None, Some("connection-1".into()))
            .unwrap_err();
        assert!(error.contains("remove it before"), "{error}");
        assert!(builtin_owner(&s, "goal-focus"));
    }

    #[test]
    fn adding_an_overridable_builtin_with_a_model_loaded_is_rejected() {
        let mut s = Session::new((100, 0));
        s.remove_checked("add-dm").unwrap();
        loaded_guard_model(&mut s);
        let error = s
            .add_remote_checked("add-dm", None, Some("connection-1".into()))
            .unwrap_err();
        assert!(error.contains("model is loaded"), "{error}");
    }

    #[test]
    fn removing_a_remote_override_restores_the_builtin() {
        let mut s = Session::new((100, 0));
        let doc = s.command_doc("add-dm").unwrap();
        s.remove_checked("add-dm").unwrap();
        s.add_remote_checked("add-dm", Some("add-dm".into()), Some("connection-1".into()))
            .unwrap();
        s.set_command_doc("add-dm", "remote add-dm");
        assert!(s.command_is_remote("add-dm"));

        s.remove_checked("add-dm").unwrap();

        assert!(builtin_owner(&s, "add-dm"));
        assert!(!s.command_is_remote("add-dm"));
        assert_eq!(s.command_doc("add-dm").as_deref(), Some(doc.as_str()));
    }

    #[test]
    fn removing_a_remote_override_with_a_model_loaded_is_rejected() {
        let mut s = Session::new((100, 0));
        s.remove_checked("add-dm").unwrap();
        s.add_remote_checked("add-dm", None, Some("connection-1".into()))
            .unwrap();
        loaded_guard_model(&mut s);

        let error = s.remove_checked("add-dm").unwrap_err();
        assert!(error.contains("model is loaded"), "{error}");
        assert!(s.command_is_remote("add-dm"));
    }

    #[test]
    fn disconnecting_restores_a_shadowed_builtin() {
        let mut s = Session::new((100, 0));
        s.remove_checked("add-dm").unwrap();
        s.add_remote_checked("add-dm", None, Some("connection-1".into()))
            .unwrap();

        s.remove_connection("connection-1");

        assert!(builtin_owner(&s, "add-dm"));
        assert!(!s.command_is_remote("add-dm"));
    }

    #[test]
    fn ordinary_commands_remain_mutable_while_a_model_is_loaded() {
        let mut s = Session::new((100, 0));
        s.add_remote_checked("task-command", None, Some("connection-1".into()))
            .unwrap();
        loaded_guard_model(&mut s);

        s.remove_checked("task-command").unwrap();

        assert!(!s.has_command("task-command"));
    }

    type HostCalls = Rc<RefCell<Vec<(String, String, Vec<Json>)>>>;

    struct TestHost {
        calls: HostCalls,
    }

    impl crate::rpc::remote_module::ModuleHost for TestHost {
        fn invoke(&self, command: &str, model: &str, args: Vec<Json>) -> Result<Vec<Json>, String> {
            self.calls
                .borrow_mut()
                .push((command.to_string(), model.to_string(), args));
            Ok(match command {
                "query-probe" => vec![Json::Bool(true)],
                "params-probe" => vec![Json::Int(2)],
                _ => vec![Json::Null],
            })
        }
    }

    struct TestRemote {
        host: Rc<TestHost>,
        connection: Option<String>,
    }

    impl TestRemote {
        fn new() -> (TestRemote, HostCalls) {
            let calls: HostCalls = Rc::new(RefCell::new(Vec::new()));
            (
                TestRemote {
                    host: Rc::new(TestHost {
                        calls: calls.clone(),
                    }),
                    connection: Some("connection-1".into()),
                },
                calls,
            )
        }
    }

    impl Remote for TestRemote {
        fn call(
            &mut self,
            _name: &str,
            _model: Option<&str>,
            _args: Vec<Json>,
        ) -> Result<Vec<Json>, String> {
            Err("test remote has no commands".into())
        }

        fn module_host(&self) -> Option<Rc<dyn crate::rpc::remote_module::ModuleHost>> {
            Some(self.host.clone())
        }

        fn connection_key(&self) -> Option<String> {
            self.connection.clone()
        }
    }

    fn define_probe_module(s: &mut Session, remote: &mut TestRemote) -> Result<Vec<Json>, String> {
        s.evaluate(
            "define-module",
            None,
            &[
                Json::Str("probe".into()),
                crate::json::parse(r#"[["probe"]]"#).unwrap(),
                crate::json::parse(r#"[[":p",[["default-value",2]]]]"#).unwrap(),
                crate::json::parse(
                    r#"[["creation","create-probe"],["query","query-probe"],["params","params-probe"]]"#,
                )
                .unwrap(),
            ],
            remote,
        )
    }

    #[test]
    fn define_module_registers_and_undefines_a_remote_module() {
        let mut s = Session::new((100, 0));
        let (mut remote, _calls) = TestRemote::new();

        let result = define_probe_module(&mut s, &mut remote).unwrap();
        assert_eq!(result, vec![Json::Str("probe".into())]);
        let descriptors = s.module_set();
        assert_eq!(descriptors.descriptors().len(), 1);
        assert_eq!(descriptors.descriptors()[0].name, "PROBE");
        assert_eq!(descriptors.descriptors()[0].buffers[0].name, "PROBE");

        let result = s
            .evaluate(
                "undefine-module",
                None,
                &[Json::Str("probe".into())],
                &mut remote,
            )
            .unwrap();
        assert_eq!(result, vec![Json::Bool(true)]);
        assert!(s.module_set().is_empty());
    }

    #[test]
    fn duplicate_module_definitions_are_rejected() {
        let mut s = Session::new((100, 0));
        let (mut remote, _calls) = TestRemote::new();
        define_probe_module(&mut s, &mut remote).unwrap();

        let error = define_probe_module(&mut s, &mut remote).unwrap_err();
        assert!(error.contains("already exists"), "{error}");
    }

    #[test]
    fn module_definition_and_removal_are_blocked_while_a_model_is_loaded() {
        let mut s = Session::new((100, 0));
        let (mut remote, _calls) = TestRemote::new();
        define_probe_module(&mut s, &mut remote).unwrap();
        loaded_guard_model(&mut s);

        let error = define_probe_module(&mut s, &mut remote).unwrap_err();
        assert!(error.contains("model is loaded"), "{error}");
        assert!(s.remove_module_factory("probe").is_err());
        let result = s
            .evaluate(
                "undefine-module",
                None,
                &[Json::Str("probe".into())],
                &mut remote,
            )
            .unwrap();
        assert_eq!(result, vec![Json::Bool(false)]);
        assert_eq!(s.module_set().descriptors().len(), 1);
    }

    #[test]
    fn disconnecting_prunes_an_unused_remote_module() {
        let mut s = Session::new((100, 0));
        let (mut remote, _calls) = TestRemote::new();
        define_probe_module(&mut s, &mut remote).unwrap();

        s.remove_connection("connection-1");

        assert!(s.module_set().is_empty());
    }

    #[test]
    fn disconnecting_defers_remote_module_cleanup_until_clear_all() {
        let mut s = Session::new((100, 0));
        let (mut remote, _calls) = TestRemote::new();
        define_probe_module(&mut s, &mut remote).unwrap();
        loaded_guard_model(&mut s);

        s.remove_connection("connection-1");
        assert_eq!(s.module_set().descriptors().len(), 1);

        s.evaluate("clear-all", None, &[], &mut remote).unwrap();
        assert!(s.module_set().is_empty());
    }

    #[test]
    fn deferred_reset_callbacks_are_queued_during_model_load() {
        let mut s = Session::new((100, 0));
        let (mut remote, _calls) = TestRemote::new();
        s.evaluate(
            "define-module",
            None,
            &[
                Json::Str("deferred".into()),
                Json::Null,
                Json::Null,
                crate::json::parse(r#"[["reset","reset-deferred"]]"#).unwrap(),
            ],
            &mut remote,
        )
        .unwrap();
        s.load_source("(define-model guard-model)").unwrap();

        let callbacks = s.take_pending_module_callbacks_with_models();
        let callback = callbacks
            .iter()
            .find(|(_, _, command, _)| command == "reset-deferred")
            .unwrap_or_else(|| panic!("no reset callback: {callbacks:?}"));
        assert!(callback.0.is_some());
        assert!(callback.1.eq_ignore_ascii_case("GUARD-MODEL"));
        assert!(callback.3.is_empty());
        assert!(!s.has_pending_module_callbacks());
    }

    #[test]
    fn update_callback_yields_before_the_next_event() {
        let mut s = Session::new((100, 0));
        let (mut remote, _calls) = TestRemote::new();
        s.evaluate(
            "define-module",
            None,
            &[
                Json::Str("probe".into()),
                crate::json::parse(r#"[["probe"]]"#).unwrap(),
                Json::Null,
                crate::json::parse(r#"[["query","query-probe"],["update","update-probe"]]"#)
                    .unwrap(),
            ],
            &mut remote,
        )
        .unwrap();
        s.load_source(
            r#"
(define-model probe-run
  (p probe
    ?probe> state free
    ==>
    !output! (probe-fired)))
"#,
        )
        .unwrap();
        assert!(!s.has_pending_module_callbacks());

        let mut stop = RunStop::Continue;
        for _ in 0..10 {
            stop = s.run_slice_reason_capped(1000, false, 1).unwrap();
            if stop == RunStop::ModuleCallback {
                break;
            }
        }
        assert_eq!(stop, RunStop::ModuleCallback);
        let callbacks = s.take_pending_module_callbacks_with_models();
        let update = callbacks
            .iter()
            .find(|(_, _, command, _)| command == "update-probe")
            .unwrap_or_else(|| panic!("no update callback: {callbacks:?}"));
        assert_eq!(update.3.len(), 2);
        assert!(!s.has_pending_module_callbacks());
    }

    #[test]
    fn chunk_specs_define_convert_and_release() {
        let mut s = Session::new((100, 0));
        loaded_guard_model(&mut s);
        let mut remote = NoRemote;
        let id = s
            .evaluate(
                "define-chunk-spec",
                None,
                &[
                    Json::Str("isa".into()),
                    Json::Str("goal".into()),
                    Json::Str("state".into()),
                    Json::Str("free".into()),
                ],
                &mut remote,
            )
            .unwrap()
            .first()
            .and_then(|value| value.as_f64())
            .expect("chunk-spec id") as i64;
        let def = s
            .evaluate(
                "chunk-spec-to-chunk-def",
                None,
                &[Json::Int(id)],
                &mut remote,
            )
            .unwrap();
        let Some(Json::Arr(items)) = def.first() else {
            panic!("no chunk definition: {def:?}");
        };
        assert_eq!(items[0], Json::Str("ISA".into()));
        assert_eq!(items[1], Json::Str("GOAL".into()));
        assert!(items.contains(&Json::Str("STATE".into())));
        assert!(items.contains(&Json::Str("FREE".into())));

        let released = s
            .evaluate("release-chunk-spec-id", None, &[Json::Int(id)], &mut remote)
            .unwrap();
        assert_eq!(released, vec![Json::Bool(true)]);
        let missing = s
            .evaluate(
                "chunk-spec-to-chunk-def",
                None,
                &[Json::Int(id)],
                &mut remote,
            )
            .unwrap();
        assert_eq!(missing, vec![Json::Null]);
    }

    #[test]
    fn scheduled_event_ids_can_be_deleted() {
        let mut s = Session::new((100, 0));
        loaded_guard_model(&mut s);
        let mut remote = NoRemote;
        let id = s
            .evaluate(
                "schedule-event-relative",
                None,
                &[
                    Json::Float(1.0),
                    Json::Str("mp-time".into()),
                    Json::Arr(Vec::new()),
                ],
                &mut remote,
            )
            .unwrap()
            .first()
            .and_then(|value| value.as_f64())
            .expect("event id") as i64;
        let removed = s
            .evaluate("delete-event", None, &[Json::Int(id)], &mut remote)
            .unwrap();
        assert_eq!(removed, vec![Json::Bool(true)]);
        let removed = s
            .evaluate("delete-event", None, &[Json::Int(id)], &mut remote)
            .unwrap();
        assert_eq!(removed, vec![Json::Bool(false)]);
    }

    #[test]
    fn spec_ids_schedule_set_and_mod_buffer_chunks() {
        let mut s = Session::new((100, 0));
        loaded_guard_model(&mut s);
        let mut remote = NoRemote;
        let set_spec = s
            .evaluate(
                "define-chunk-spec",
                None,
                &[
                    Json::Str("isa".into()),
                    Json::Str("goal".into()),
                    Json::Str("state".into()),
                    Json::Str("free".into()),
                ],
                &mut remote,
            )
            .unwrap()[0]
            .as_f64()
            .unwrap() as i64;
        let options = Json::Arr(vec![
            Json::Arr(vec![Json::Str("module".into()), Json::Str("goal".into())]),
            Json::Arr(vec![Json::Str("priority".into()), Json::Str(":max".into())]),
        ]);
        s.evaluate(
            "schedule-set-buffer-chunk",
            None,
            &[
                Json::Str("goal".into()),
                Json::Int(set_spec),
                Json::Float(0.0),
                options,
            ],
            &mut remote,
        )
        .unwrap();
        s.evaluate("run", None, &[Json::Float(0.1)], &mut remote)
            .unwrap();
        let chunk = s
            .evaluate(
                "buffer-read",
                None,
                &[Json::Str("goal".into())],
                &mut remote,
            )
            .unwrap();
        assert!(chunk.first().and_then(|value| value.as_str()).is_some());

        let mod_spec = s
            .evaluate(
                "define-chunk-spec",
                None,
                &[
                    Json::Str("isa".into()),
                    Json::Str("goal".into()),
                    Json::Str("state".into()),
                    Json::Str("busy".into()),
                ],
                &mut remote,
            )
            .unwrap()[0]
            .as_f64()
            .unwrap() as i64;
        s.evaluate(
            "schedule-mod-buffer-chunk",
            None,
            &[
                Json::Str("goal".into()),
                Json::Int(mod_spec),
                Json::Float(0.0),
                Json::Arr(vec![
                    Json::Arr(vec![Json::Str("module".into()), Json::Str("goal".into())]),
                    Json::Arr(vec![Json::Str("priority".into()), Json::Int(20)]),
                ]),
            ],
            &mut remote,
        )
        .unwrap();
        s.evaluate("run", None, &[Json::Float(0.1)], &mut remote)
            .unwrap();
        let value = s
            .evaluate(
                "buffer-slot-value",
                None,
                &[Json::Str("goal".into()), Json::Str("state".into())],
                &mut remote,
            )
            .unwrap();
        assert_eq!(
            value
                .first()
                .and_then(|value| value.as_str())
                .map(str::to_ascii_lowercase)
                .as_deref(),
            Some("busy"),
            "{value:?}"
        );
    }

    struct MergeRemote;

    impl Remote for MergeRemote {
        fn call(
            &mut self,
            name: &str,
            _model: Option<&str>,
            args: Vec<Json>,
        ) -> Result<Vec<Json>, String> {
            if name.eq_ignore_ascii_case("merge-py-chunks") {
                let left = args.first().and_then(Json::as_f64).unwrap_or(0.0);
                return Ok(vec![Json::Int(left as i64 + 1)]);
            }
            Ok(vec![Json::Null])
        }
    }

    #[test]
    fn chunk_parameter_commands_match_and_merge_external_chunks() {
        let mut s = Session::new((100, 0));
        let mut remote = MergeRemote;
        s.evaluate(
            "extend-chunks",
            None,
            &[Json::Str("ct".into())],
            &mut remote,
        )
        .unwrap();
        s.evaluate(
            "extend-chunks",
            None,
            &[
                Json::Str("count".into()),
                Json::Arr(vec![Json::Arr(vec![
                    Json::Str("merge-value-function".into()),
                    Json::Str("'merge-py-chunks'".into()),
                ])]),
            ],
            &mut remote,
        )
        .unwrap();
        s.evaluate(
            "load-act-r-model",
            None,
            &[Json::Str(fixture_model("tutorial;unit1;count.lisp"))],
            &mut remote,
        )
        .unwrap();

        let names = s
            .evaluate(
                "define-chunks",
                None,
                &[Json::Arr(vec![
                    Json::Str("dup".into()),
                    Json::Str("ISA".into()),
                    Json::Str("number".into()),
                    Json::Str("number".into()),
                    Json::Str("one".into()),
                    Json::Str("next".into()),
                    Json::Str("two".into()),
                ])],
                &mut remote,
            )
            .unwrap();
        assert_eq!(names, vec![Json::Arr(vec![Json::Str("DUP".into())])]);

        s.evaluate(
            "set-chunk-ct",
            None,
            &[Json::Str("one".into()), Json::Int(7)],
            &mut remote,
        )
        .unwrap();
        let ct = s
            .evaluate("chunk-ct", None, &[Json::Str("one".into())], &mut remote)
            .unwrap();
        assert_eq!(ct, vec![Json::Int(7)]);

        let spec = s
            .evaluate(
                "define-chunk-spec",
                None,
                &[
                    Json::Str("ISA".into()),
                    Json::Str("number".into()),
                    Json::Str("number".into()),
                    Json::Str("one".into()),
                ],
                &mut remote,
            )
            .unwrap()[0]
            .as_f64()
            .unwrap() as i64;
        let found = s
            .evaluate(
                "find-matching-chunks",
                None,
                &[
                    Json::Int(spec),
                    Json::Arr(vec![Json::Str("ONE".into()), Json::Str("TWO".into())]),
                ],
                &mut remote,
            )
            .unwrap();
        assert_eq!(found, vec![Json::Arr(vec![Json::Str("ONE".into())])]);

        s.add_remote("merge-py-chunks", None, Some("connection-1".into()));
        for chunk in ["one", "dup"] {
            s.evaluate(
                "set-chunk-count",
                None,
                &[Json::Str(chunk.into()), Json::Int(1)],
                &mut remote,
            )
            .unwrap();
        }
        let merged = s
            .evaluate(
                "merge-chunks",
                None,
                &[Json::Str("one".into()), Json::Str("dup".into())],
                &mut remote,
            )
            .unwrap();
        assert_eq!(merged, vec![Json::Str("ONE".into())]);
        let count = s
            .evaluate("chunk-count", None, &[Json::Str("one".into())], &mut remote)
            .unwrap();
        assert_eq!(count, vec![Json::Int(2)]);
    }

    #[test]
    fn scheduled_destination_prepends_the_model_name() {
        let mut s = Session::new((100, 0));
        let mut remote = MergeRemote;
        s.evaluate(
            "load-act-r-model",
            None,
            &[Json::Str(fixture_model("tutorial;unit1;count.lisp"))],
            &mut remote,
        )
        .unwrap();
        s.add_remote("retrieved-chunk", None, Some("connection-1".into()));
        s.evaluate(
            "schedule-event-relative",
            None,
            &[
                Json::Float(0.0),
                Json::Str("retrieved-chunk".into()),
                Json::Arr(vec![
                    Json::Arr(vec![
                        Json::Str("params".into()),
                        Json::Arr(vec![Json::Str("probe".into())]),
                    ]),
                    Json::Arr(vec![
                        Json::Str("destination".into()),
                        Json::Str("declarative".into()),
                    ]),
                ]),
            ],
            &mut remote,
        )
        .unwrap();
        s.evaluate("run", None, &[Json::Float(0.1)], &mut remote)
            .unwrap();
        let fired = s.take_fired_task_commands();
        let call = fired
            .iter()
            .find(|(name, _)| name == "RETRIEVED-CHUNK")
            .unwrap_or_else(|| panic!("no retrieved-chunk command: {fired:?}"));
        assert_eq!(call.1, vec!["COUNT".to_string(), "PROBE".to_string()]);
    }

    #[test]
    fn undefine_goal_is_allowed_without_a_model() {
        let mut s = Session::new((100, 0));
        let mut remote = NoRemote;
        let result = s
            .evaluate(
                "undefine-module",
                None,
                &[Json::Str("goal".into())],
                &mut remote,
            )
            .unwrap();
        assert_eq!(result, vec![Json::Bool(true)]);
        assert!(s.suppressed_builtin_modules().contains("goal"));
    }

    #[test]
    fn scheduled_release_chunk_spec_removes_the_id() {
        let mut s = Session::new((100, 0));
        loaded_guard_model(&mut s);
        let mut remote = NoRemote;
        let id = s
            .evaluate(
                "define-chunk-spec",
                None,
                &[
                    Json::Str("isa".into()),
                    Json::Str("goal".into()),
                    Json::Str("state".into()),
                    Json::Str("free".into()),
                ],
                &mut remote,
            )
            .unwrap()[0]
            .as_f64()
            .unwrap() as i64;
        s.evaluate(
            "schedule-event-now",
            None,
            &[
                Json::Str("release-chunk-spec-id".into()),
                Json::Arr(vec![Json::Arr(vec![
                    Json::Str("params".into()),
                    Json::Arr(vec![Json::Int(id)]),
                ])]),
            ],
            &mut remote,
        )
        .unwrap();
        s.evaluate("run", None, &[Json::Float(0.1)], &mut remote)
            .unwrap();
        let def = s
            .evaluate(
                "chunk-spec-to-chunk-def",
                None,
                &[Json::Int(id)],
                &mut remote,
            )
            .unwrap();
        assert_eq!(def, vec![Json::Null]);
    }

    #[test]
    fn set_buffer_failure_targets_an_empty_buffer() {
        let mut s = Session::new((100, 0));
        loaded_guard_model(&mut s);
        let mut remote = NoRemote;
        let result = s
            .evaluate(
                "set-buffer-failure",
                None,
                &[Json::Str("goal".into())],
                &mut remote,
            )
            .unwrap();
        assert_eq!(result, vec![Json::Bool(true)]);
        let result = s
            .evaluate(
                "set-buffer-failure",
                None,
                &[Json::Str("missing-buffer".into())],
                &mut remote,
            )
            .unwrap();
        assert_eq!(result, vec![Json::Bool(false)]);
    }

    #[test]
    fn remote_module_create_params_and_query_reach_the_host() {
        let mut s = Session::new((100, 0));
        let (mut remote, calls) = TestRemote::new();
        define_probe_module(&mut s, &mut remote).unwrap();

        s.load_source(
            r#"
(define-model probe-run
  (p probe
    ?probe> state free
    ==>
    !output! (probe-fired)))
"#,
        )
        .unwrap();
        s.evaluate("run-n-events", None, &[Json::Int(5)], &mut NoRemote)
            .unwrap();

        let calls = calls.borrow();
        assert!(
            calls
                .iter()
                .any(|(command, model, _)| command == "create-probe"
                    && model.eq_ignore_ascii_case("PROBE-RUN")),
            "{calls:?}"
        );
        assert!(
            calls
                .iter()
                .any(|(command, _, _)| command == "params-probe"),
            "{calls:?}"
        );
        let query = calls
            .iter()
            .find(|(command, _, _)| command == "query-probe")
            .unwrap_or_else(|| panic!("no query callback: {calls:?}"));
        assert_eq!(
            query.2,
            vec![
                Json::Str("PROBE".into()),
                Json::Str("STATE".into()),
                Json::Str("FREE".into())
            ]
        );
    }

    #[test]
    fn remote_monitor_receives_the_trace() {
        let root = fixture_root();
        if !root.is_dir() {
            return;
        }
        let mut s = Session::new((100, 0));
        let mut remote = Collecting::default();
        s.add_remote("sink", None, Some("me".into()));
        s.add_monitor("model-trace", "sink", MonitorWhen::Simple);
        s.evaluate(
            "load-act-r-model",
            None,
            &[Json::Str(fixture_model("tutorial;unit1;count.lisp"))],
            &mut remote,
        )
        .unwrap();
        // Parameter getters and the RNG work once a model is loaded.
        assert_eq!(
            s.evaluate(
                "get-parameter-value",
                None,
                &[Json::Str(":esc".into())],
                &mut remote
            )
            .unwrap()[0],
            Json::Str("T".into())
        );
        s.evaluate("run", None, &[Json::Int(10)], &mut remote)
            .unwrap();
        let lines = s.take_trace_events();
        for (l, kind) in lines {
            s.deliver_trace(&l, kind, &mut remote);
        }
        assert!(
            remote
                .lines
                .iter()
                .any(|l| l.contains("PRODUCTION-FIRED START")),
            "monitor saw {:?}",
            remote.lines
        );
        // count.lisp emits a fixed 48-line trace.
        assert_eq!(remote.lines.len(), 48);
        assert!(remote.lines.iter().all(|l| l.ends_with('\n')));
    }

    #[test]
    fn dm_and_sdm_print_and_return_names() {
        let root = fixture_root();
        if !root.is_dir() {
            return;
        }
        let mut s = Session::new((100, 0));
        let mut remote = NoRemote;
        s.evaluate(
            "load-act-r-model",
            None,
            &[Json::Str(fixture_model("tutorial;unit1;addition.lisp"))],
            &mut remote,
        )
        .unwrap();
        // `dm` prints all chunks newest-first and returns the names.
        let r = s.evaluate("dm", None, &[], &mut remote).unwrap();
        let Json::Arr(names) = &r[0] else {
            panic!("dm result not a list: {r:?}")
        };
        assert_eq!(names.len(), 11);
        assert_eq!(names[0], Json::Str("TEN".into()));
        assert_eq!(names[10], Json::Str("ZERO".into()));
        // `sdm '- addend1 1'` excludes the chunk whose addend1 is 1.
        let mut s = Session::new((100, 0));
        s.evaluate(
            "load-act-r-model",
            None,
            &[Json::Str(fixture_model(
                "tutorial;unit1;tutor-model-solution.lisp",
            ))],
            &mut remote,
        )
        .unwrap();
        let r = s
            .evaluate(
                "sdm",
                None,
                &[
                    Json::Str("-".into()),
                    Json::Str("addend1".into()),
                    Json::Str("1".into()),
                ],
                &mut remote,
            )
            .unwrap();
        let Json::Arr(names) = &r[0] else {
            panic!("sdm result not a list: {r:?}")
        };
        let names: Vec<String> = names
            .iter()
            .filter_map(|n| n.as_str().map(str::to_string))
            .collect();
        assert_eq!(names, vec!["FACT34", "FACT67", "FACT103"]);
    }

    #[test]
    fn chunk_queries_and_add_dm() {
        let root = fixture_root();
        if !root.is_dir() {
            return;
        }
        let mut s = Session::new((100, 0));
        let mut remote = NoRemote;
        s.evaluate(
            "load-act-r-model",
            None,
            &[Json::Str(fixture_model("tutorial;unit1;count.lisp"))],
            &mut remote,
        )
        .unwrap();
        let slot = |s: &mut Session, name: &str, sl: &str| {
            s.evaluate(
                "chunk-slot-value",
                None,
                &[Json::Str(name.into()), Json::Str(sl.into())],
                &mut NoRemote,
            )
            .unwrap()[0]
                .clone()
        };
        assert_eq!(slot(&mut s, "one", "next"), Json::Str("TWO".into()));
        // `add-dm` at run time adds a DM chunk.
        s.evaluate(
            "add-dm",
            None,
            &[Json::Arr(vec![
                Json::Str("myc".into()),
                Json::Str("ISA".into()),
                Json::Str("number".into()),
                Json::Str("number".into()),
                Json::Str("nine".into()),
            ])],
            &mut remote,
        )
        .unwrap();
        assert_eq!(slot(&mut s, "myc", "number"), Json::Str("NINE".into()));
    }

    #[test]
    fn run_returns_elapsed_time_and_get_time_returns_ms() {
        let root = fixture_root();
        if !root.is_dir() {
            return;
        }
        let mut s = Session::new((100, 0));
        let mut remote = NoRemote;
        s.evaluate(
            "load-act-r-model",
            None,
            &[Json::Str(fixture_model("tutorial;unit1;count.lisp"))],
            &mut remote,
        )
        .unwrap();
        s.evaluate("reset", None, &[], &mut remote).unwrap();

        let n2 = s
            .evaluate("run-n-events", None, &[Json::Int(2)], &mut remote)
            .unwrap();
        assert_eq!(n2, vec![Json::Float(0.0), Json::Int(2), Json::Null]);
        let time = s
            .evaluate("get-time", None, &[Json::Bool(true)], &mut remote)
            .unwrap();
        assert_eq!(time, vec![Json::Int(0)]);

        let until = s
            .evaluate("run-until-time", None, &[Json::Float(0.3)], &mut remote)
            .unwrap();
        assert_eq!(until[0], Json::Float(0.3));
        assert!(matches!(until[1], Json::Int(n) if n > 0));
        assert_eq!(until[2], Json::Null);
        let time = s
            .evaluate("get-time", None, &[Json::Bool(true)], &mut remote)
            .unwrap();
        assert_eq!(time, vec![Json::Int(300)]);
    }

    #[test]
    fn goal_focus_accepts_a_spec_list() {
        let root = fixture_root();
        if !root.is_dir() {
            return;
        }
        let mut s = Session::new((100, 0));
        let mut remote = NoRemote;
        s.evaluate(
            "load-act-r-model",
            None,
            &[Json::Str(fixture_model("tutorial;unit1;semantic.lisp"))],
            &mut remote,
        )
        .unwrap();
        s.evaluate(
            "goal-focus",
            None,
            &[Json::Arr(vec![
                Json::Str("ISA".into()),
                Json::Str("is-member".into()),
                Json::Str("object".into()),
                Json::Str("canary".into()),
                Json::Str("category".into()),
                Json::Str("animal".into()),
            ])],
            &mut remote,
        )
        .unwrap();
        assert!(s.has_command("run"));
        assert!(!s.has_command("nope"));
    }

    #[test]
    fn trace_history_records_carry_detail_and_model() {
        let root = fixture_root();
        if !root.is_dir() {
            return;
        }
        let mut s = Session::new((100, 0));
        let mut r = NoRemote;
        s.evaluate(
            "load-act-r-model",
            None,
            &[Json::Str(fixture_model("tutorial;unit1;count.lisp"))],
            &mut r,
        )
        .unwrap();
        s.evaluate(
            "record-history",
            None,
            &[Json::Str("trace-history".into())],
            &mut r,
        )
        .unwrap();
        s.evaluate("run", None, &[Json::Int(10)], &mut r).unwrap();
        let _ = s.take_trace();

        let all = s.history_records("TRACE-HISTORY").unwrap();
        let low_req = Json::Str("low".into());
        let low = filter_history_records(all.clone(), None, None, Some(&low_req));
        assert!(!low.is_empty());
        for rec in &low {
            let Json::Arr(fields) = crate::json::parse(rec).unwrap() else {
                panic!("low trace record is not an array");
            };
            assert_eq!(fields[1].as_str(), Some("low"));
        }
        let med_req = Json::Str("medium".into());
        let medium = filter_history_records(all.clone(), None, None, Some(&med_req));
        assert!(medium.len() >= low.len());
        for rec in &medium {
            let Json::Arr(fields) = crate::json::parse(rec).unwrap() else {
                panic!("medium trace record is not an array");
            };
            assert!(matches!(fields[1].as_str(), Some("low" | "medium")));
        }

        let id = s
            .evaluate(
                "start-incremental-history-data",
                None,
                &[Json::Str("trace-history".into()), Json::Int(16000)],
                &mut r,
            )
            .unwrap()[0]
            .clone();
        let chunk = s
            .evaluate("get-incremental-history-data", None, &[id], &mut r)
            .unwrap();
        let Json::Arr(records) = crate::json::parse(chunk[0].as_str().unwrap()).unwrap() else {
            panic!("trace history is not an array");
        };
        assert!(!records.is_empty());
        let mut saw_low = false;
        let mut saw_medium = false;
        for rec in records {
            let Json::Arr(fields) = rec else {
                panic!("trace record is not an array");
            };
            assert_eq!(fields.len(), 4);
            let detail = fields[1].as_str().expect("trace detail");
            assert!(matches!(detail, "low" | "medium" | "high"));
            assert_eq!(fields[2].as_str(), Some("COUNT"));
            assert!(fields[3].as_str().is_some_and(|s| !s.is_empty()));
            saw_low |= detail == "low";
            saw_medium |= detail == "medium";
        }
        assert!(saw_low, "count trace should contain low-detail lines");
        assert!(saw_medium, "count trace should contain medium-detail lines");
    }

    #[test]
    fn multi_model_trace_history_carries_each_model_name() {
        let root = fixture_root();
        if !root.is_dir() {
            return;
        }
        let mut s = Session::new((100, 0));
        let mut r = NoRemote;
        s.evaluate(
            "load-act-r-model",
            None,
            &[Json::Str(multi_model_fixture())],
            &mut r,
        )
        .unwrap();
        s.evaluate(
            "record-history",
            None,
            &[Json::Str("trace-history".into())],
            &mut r,
        )
        .unwrap();
        s.evaluate("run", None, &[Json::Int(10)], &mut r).unwrap();
        let _ = s.take_trace();

        let records = s.history_records("TRACE-HISTORY").unwrap();
        let mut models = std::collections::BTreeSet::new();
        for rec in records {
            let Json::Arr(fields) = crate::json::parse(&rec).unwrap() else {
                panic!("trace record is not an array");
            };
            models.insert(fields[2].as_str().unwrap_or("").to_string());
        }
        assert!(models.contains("COUNT"), "{models:?}");
        assert!(models.contains("ADDITION"), "{models:?}");
    }
}

/// A `goal-focus` argument: a flat `["ISA","type","slot","val", â€¦]` list (a
/// chunk spec) or a chunk name string.
/// `decode-string-names` (`dispatcher.lisp:2413`) for one remote argument:
/// `mod-focus-external` (`goal.lisp:375`) applies it to every slot/value.
/// A `'quoted'` string is the *string* it wraps (`'lawyer'` -> `"lawyer"`);
/// anything else is a symbol name (`person` -> `PERSON`). Numbers pass
/// through unchanged.
fn decode_string_name(j: &Json) -> Sexp {
    match j {
        Json::Str(s) => {
            let b = s.as_bytes();
            if b.len() > 1 && b[0] == b'\'' && b[b.len() - 1] == b'\'' {
                Sexp::Str(s[1..s.len() - 1].to_string())
            } else {
                Sexp::Sym(s.to_uppercase())
            }
        }
        other => json_to_sexp(other),
    }
}

/// A `mod-focus` argument: slot/value pairs, given either as one flat array
/// (`'{<slot> <value>}*`) or as separate arguments.
fn mod_focus_slots(args: &[Json]) -> Result<Vec<(String, Sexp)>, String> {
    let flat: Vec<Json> = match args {
        [Json::Arr(items)] => items.clone(),
        other => other.to_vec(),
    };
    let mut slots = Vec::new();
    let mut i = 0;
    while i + 1 < flat.len() {
        let k = flat[i]
            .as_str()
            .ok_or_else(|| "mod-focus needs slot names".to_string())?;
        slots.push((k.to_uppercase(), decode_string_name(&flat[i + 1])));
        i += 2;
    }
    Ok(slots)
}

fn priority_from_json(value: Option<&Json>) -> Prio {
    match value {
        Some(Json::Str(value)) if value.eq_ignore_ascii_case(":max") => Prio::Max,
        Some(Json::Str(value)) if value.eq_ignore_ascii_case(":min") => Prio::Min,
        Some(Json::Str(_)) => Prio::Num(0),
        Some(value) => Prio::Num(value.as_f64().unwrap_or(0.0) as i64),
        None => Prio::Num(0),
    }
}

fn spec_new_chunk(spec: crate::engine::module::ChunkSpecRecord) -> NewChunk {
    if spec.ctype.is_empty() && spec.slots.is_empty() {
        if let Some(name) = spec.name {
            return NewChunk::Named(name);
        }
    }
    NewChunk::Spec {
        ctype: spec.ctype,
        slots: spec.slots,
        neg: spec.negated,
        rels: spec.relative,
        bare: spec.bare,
    }
}

fn goal_desc(args: &[Json]) -> Result<ChunkDesc, String> {
    match args.first() {
        Some(Json::Str(name)) => Ok(ChunkDesc::Named(name.to_uppercase())),
        Some(Json::Arr(items)) => {
            let forms: Vec<Sexp> = items.iter().map(json_to_sexp).collect();
            model::parse_chunk_desc(&forms).map_err(|e| e.to_string())
        }
        Some(Json::Null) | None => Err("goal-focus needs an argument".into()),
        _ => Err("bad goal-focus argument".into()),
    }
}
