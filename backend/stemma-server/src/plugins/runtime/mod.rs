/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Running plugin code (4e): wasmtime, with the component model, and the
//! contract in `stemma-plugin-sdk/wit/plugin.wit` (4d).
//!
//! **Sandbox.** WASI is linked with nothing in it: no folders, network,
//! environment or terminal. Randomness comes from the call's `seed` and
//! the clocks stand still at the call's `now-ms`, so the only way to learn
//! the time is `call-context`.
//!
//! **Limits.** Each call gets at most 10⁹ fuel, 64 MiB of memory and 5
//! seconds of the plugin's own running time; time spent in host imports
//! doesn't count. Each transaction allows 10¹⁰ fuel and 100,000 calls, and
//! plugin calls may nest 8 deep. Going over any limit fails the call, and so
//! the transaction.
//!
//! **Instances.** A [`Session`] (one per transaction) keeps a few finished
//! instances of each release for reuse. A call into a release whose
//! instance is busy (a plugin re-entering itself through the host) gets a
//! fresh one. An instance holds no reference to the transaction once its
//! call returns, so committing never waits on plugin code. A retried
//! transaction gets a new session, and so new instances.
//!
//! **Which imports.** Each call says which host imports it may use (D47):
//! none, read-only, or all. Using one that isn't allowed stops the plugin.
//!
//! Nothing here writes to the database directly: a plugin's writes go
//! through the write path (`write::apply_as`), like everyone else's.

pub mod calls;
pub mod files;
pub mod host;

use super::registry::Release;
use crate::read::Source;
use crate::write::{copy_error, Acting, Ctx, Principal, WriteError};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};
use wasmtime::component::{HasSelf, Linker, ResourceTable};
use wasmtime::{Config, Engine, Store, StoreLimits, StoreLimitsBuilder, UpdateDeadline};
use wasmtime_wasi::{WasiCtx, WasiCtxView, WasiView};

mod bindings {
    wasmtime::component::bindgen!({
        path: "../stemma-plugin-sdk/wit/plugin.wit",
        world: "plugin",
        imports: { default: async | trappable },
        exports: { default: async },
    });
}

pub use bindings::stemma::plugin::types as wit;
pub use bindings::{Plugin as Bindings, PluginPre};

pub const CALL_FUEL: u64 = 1_000_000_000;
pub const TXN_FUEL: u64 = 10_000_000_000;
pub const TXN_CALLS: u64 = 100_000;
pub const MAX_MEMORY: usize = 64 * 1024 * 1024;
pub const GUEST_TIME: Duration = Duration::from_secs(5);
pub const MAX_INSTANCE_DEPTH: usize = 8;
pub const MAX_HOOK_DEPTH: usize = 4;
const TICK: Duration = Duration::from_millis(10);
const POOLED_PER_RELEASE: usize = 4;

/// Which host imports a call may use (D47).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Imports {
    None,
    Read,
    Write,
}

/// What a call reads and writes through.
#[derive(Clone)]
pub enum Access {
    None,
    Read(Source),
    Write(Ctx),
}

impl Access {
    pub fn source(&self) -> Option<Source> {
        match self {
            Access::None => None,
            Access::Read(s) => Some(s.clone()),
            Access::Write(c) => Some(Source::Write(c.clone())),
        }
    }
}

static ENGINE: LazyLock<Engine> = LazyLock::new(|| {
    let mut c = Config::new();
    c.wasm_component_model(true);
    c.consume_fuel(true);
    c.epoch_interruption(true);
    let engine = Engine::new(&c).expect("the WASM engine can't start");
    let ticking = engine.clone();
    std::thread::Builder::new()
        .name("stemma-plugin-clock".into())
        .spawn(move || loop {
            std::thread::sleep(TICK);
            ticking.increment_epoch();
        })
        .expect("the plugin clock can't start");
    engine
});

static LINKER: LazyLock<Linker<State>> = LazyLock::new(|| {
    let mut l = Linker::new(&ENGINE);
    wasmtime_wasi::p2::add_to_linker_async(&mut l).expect("WASI can't be linked");
    Bindings::add_to_linker::<State, HasSelf<State>>(&mut l, |s| s).expect("the host imports can't be linked");
    l
});

static COMPILED: LazyLock<Mutex<HashMap<String, Arc<PluginPre<State>>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// Compiles a plugin's WASM and checks it provides the contract, so a bad
/// package is refused when it is installed rather than when it is used.
pub async fn prepare(wasm: Vec<u8>) -> Result<Arc<PluginPre<State>>, String> {
    tokio::task::spawn_blocking(move || {
        let component = wasmtime::component::Component::new(&ENGINE, &wasm).map_err(|e| format!("it isn't a WASM component: {e}"))?;
        let pre = LINKER
            .instantiate_pre(&component)
            .map_err(|e| format!("it needs something the server doesn't offer: {e}"))?;
        PluginPre::new(pre).map(Arc::new).map_err(|e| format!("it doesn't provide everything a plugin must: {e}"))
    })
    .await
    .map_err(|e| format!("it couldn't be compiled: {e}"))?
}

async fn compiled(release: &Release) -> Result<Arc<PluginPre<State>>, WriteError> {
    let key = release.key();
    if let Some(p) = COMPILED.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
        return Ok(p.clone());
    }
    let failed = |m: String| WriteError::PluginFailed { plugin: release.name().to_string(), message: m };
    let hash = release.package.clone().filter(|_| release.has_wasm).ok_or_else(|| failed("it has no code".into()))?;
    let bytes = super::lifecycle::package_bytes(&hash).await.map_err(|e| failed(format!("its package can't be read: {e:#}")))?;
    let pkg = super::package::read(&bytes).map_err(|e| failed(format!("its package can't be read: {e:#}")))?;
    let wasm = pkg.wasm.ok_or_else(|| failed("it has no code".into()))?;
    let pre = prepare(wasm).await.map_err(failed)?;
    COMPILED.lock().unwrap_or_else(|e| e.into_inner()).insert(key, pre.clone());
    Ok(pre)
}

/// Forgets compiled code for `release`, e.g. when it is removed.
pub fn forget(release_key: &str) {
    COMPILED.lock().unwrap_or_else(|e| e.into_inner()).remove(release_key);
}

/// A clock that always says the call's `now-ms`.
struct StillClock(Arc<AtomicI64>);

impl wasmtime_wasi::HostWallClock for StillClock {
    fn resolution(&self) -> Duration {
        Duration::from_millis(1)
    }

    fn now(&self) -> Duration {
        Duration::from_millis(self.0.load(Ordering::SeqCst).max(0) as u64)
    }
}

impl wasmtime_wasi::HostMonotonicClock for StillClock {
    fn resolution(&self) -> u64 {
        1_000_000
    }

    fn now(&self) -> u64 {
        (self.0.load(Ordering::SeqCst).max(0) as u64).saturating_mul(1_000_000)
    }
}

/// Random numbers from the call's `seed` (SplitMix64).
struct SeededRandom(Arc<AtomicU64>);

impl rand_core::TryRng for SeededRandom {
    type Error = std::convert::Infallible;

    fn try_next_u32(&mut self) -> Result<u32, Self::Error> {
        Ok((self.try_next_u64()? >> 32) as u32)
    }

    fn try_next_u64(&mut self) -> Result<u64, Self::Error> {
        let mut z = self.0.fetch_add(0x9E37_79B9_7F4A_7C15, Ordering::SeqCst).wrapping_add(0x9E37_79B9_7F4A_7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        Ok(z ^ (z >> 31))
    }

    fn try_fill_bytes(&mut self, dst: &mut [u8]) -> Result<(), Self::Error> {
        for chunk in dst.chunks_mut(8) {
            let v = self.try_next_u64()?.to_le_bytes();
            chunk.copy_from_slice(&v[..chunk.len()]);
        }
        Ok(())
    }
}

/// The plugin's own running time in the current call.
struct Timing {
    left: Duration,
    mark: Instant,
    host: Duration,
    since: Option<Instant>,
}

/// What a running call is allowed to do and works through.
#[derive(Clone)]
pub struct CallState {
    pub release: Arc<Release>,
    pub session: Arc<Session>,
    pub imports: Imports,
    pub access: Access,
    pub acting: Acting,
    pub principal: Principal,
    pub what: &'static str,
    pub context: wit::CallContext,
}

pub struct State {
    wasi: WasiCtx,
    table: ResourceTable,
    limits: StoreLimits,
    pub(crate) call: Option<CallState>,
    clock: Arc<AtomicI64>,
    seed: Arc<AtomicU64>,
    time: Timing,
}

impl WasiView for State {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView { ctx: &mut self.wasi, table: &mut self.table }
    }
}

impl State {
    fn new() -> State {
        let clock = Arc::new(AtomicI64::new(0));
        let seed = Arc::new(AtomicU64::new(0));
        let wasi = wasmtime_wasi::WasiCtxBuilder::new()
            .allow_tcp(false)
            .allow_udp(false)
            .allow_ip_name_lookup(false)
            .wall_clock(StillClock(clock.clone()))
            .monotonic_clock(StillClock(clock.clone()))
            .secure_random(SeededRandom(seed.clone()))
            .insecure_random(SeededRandom(seed.clone()))
            .build();
        State {
            wasi,
            table: ResourceTable::new(),
            limits: StoreLimitsBuilder::new().memory_size(MAX_MEMORY).trap_on_grow_failure(true).build(),
            call: None,
            clock,
            seed,
            time: Timing { left: GUEST_TIME, mark: Instant::now(), host: Duration::ZERO, since: None },
        }
    }

    pub(crate) fn time_in(&mut self) {
        self.time.since = Some(Instant::now());
    }

    pub(crate) fn time_out(&mut self) {
        if let Some(s) = self.time.since.take() {
            self.time.host += s.elapsed();
        }
    }
}

#[derive(Debug)]
struct TimeUp;

impl std::fmt::Display for TimeUp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "it ran for more than {} seconds", GUEST_TIME.as_secs())
    }
}

impl std::error::Error for TimeUp {}

/// A host import used where it isn't allowed. It stops the plugin.
#[derive(Debug)]
pub struct NotAllowed(pub String);

impl std::fmt::Display for NotAllowed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for NotAllowed {}

struct Pooled {
    store: Store<State>,
    plugin: Bindings,
}

/// Plugin calls made for one transaction: their budget, their nesting, the
/// instances kept for reuse, and the last error a host import reported.
pub struct Session {
    fuel_left: AtomicU64,
    calls_left: AtomicU64,
    depth: AtomicUsize,
    pool: Mutex<HashMap<String, Vec<Pooled>>>,
    host_error: Mutex<Option<WriteError>>,
    poisoned: AtomicBool,
    open_files: Mutex<Vec<u32>>,
}

impl Drop for Session {
    fn drop(&mut self) {
        let open = std::mem::take(&mut *self.open_files.lock().unwrap_or_else(|e| e.into_inner()));
        files::abandon(&open);
    }
}

impl Session {
    pub(crate) fn opened(&self, handle: u32) {
        self.open_files.lock().unwrap_or_else(|e| e.into_inner()).push(handle);
    }

    pub(crate) fn closed(&self, handle: u32) {
        self.open_files.lock().unwrap_or_else(|e| e.into_inner()).retain(|h| *h != handle);
    }

    pub fn new() -> Arc<Session> {
        Arc::new(Session {
            fuel_left: AtomicU64::new(TXN_FUEL),
            calls_left: AtomicU64::new(TXN_CALLS),
            depth: AtomicUsize::new(0),
            open_files: Mutex::new(Vec::new()),
            pool: Mutex::new(HashMap::new()),
            host_error: Mutex::new(None),
            poisoned: AtomicBool::new(false),
        })
    }

    /// Notes a database error met while reading for plugin code (D46).
    pub fn poison(&self, e: &WriteError) {
        if matches!(e, WriteError::Database(_) | WriteError::Transient(_) | WriteError::Unavailable | WriteError::Poisoned) {
            self.poisoned.store(true, Ordering::SeqCst);
            self.note_error(e);
        }
    }

    pub fn is_poisoned(&self) -> bool {
        self.poisoned.load(Ordering::SeqCst)
    }

    /// Remembers what a host import reported, so an error a plugin passes
    /// on keeps its meaning (a conflict stays a conflict).
    pub fn note_error(&self, e: &WriteError) {
        let mut held = self.host_error.lock().unwrap_or_else(|p| p.into_inner());
        if !(matches!(held.as_ref(), Some(WriteError::Transient(_) | WriteError::Database(_))) && self.is_poisoned()) {
            *held = Some(copy_error(e));
        }
    }

    /// The error for a plugin's own `error` result: what the host reported,
    /// if the plugin passed that on, or else a refusal in the plugin's words.
    pub fn plugin_error(&self, release: &Release, message: String) -> WriteError {
        let held = self.host_error.lock().unwrap_or_else(|p| p.into_inner());
        match held.as_ref() {
            Some(e) if e.to_string() == message => copy_error(e),
            _ => WriteError::Refused { plugin: release.name().to_string(), message },
        }
    }

    fn poisoned_error(&self) -> WriteError {
        self.host_error
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .as_ref()
            .map(copy_error)
            .unwrap_or(WriteError::Poisoned)
    }

    fn take_instance(&self, key: &str) -> Option<Pooled> {
        self.pool.lock().unwrap_or_else(|e| e.into_inner()).get_mut(key).and_then(Vec::pop)
    }

    fn give_back(&self, key: String, p: Pooled) {
        let mut pool = self.pool.lock().unwrap_or_else(|e| e.into_inner());
        let list = pool.entry(key).or_default();
        if list.len() < POOLED_PER_RELEASE {
            list.push(p);
        }
    }

    /// Drops every kept instance.
    pub fn clear(&self) {
        self.pool.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    pub fn depth(&self) -> usize {
        self.depth.load(Ordering::SeqCst)
    }
}

struct Depth<'a>(&'a AtomicUsize);

impl Drop for Depth<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

fn server_url() -> String {
    std::env::var("STEMMA_SERVER_URL").ok().filter(|u| !u.trim().is_empty()).unwrap_or_else(|| {
        let port = std::env::var("PORT").unwrap_or_else(|_| "3000".into());
        format!("http://localhost:{port}")
    })
}

/// A fresh `call-context`: the time now, the server's address, and a new
/// random seed.
pub fn call_context() -> wit::CallContext {
    let (seed, _) = uuid::Uuid::new_v4().as_u64_pair();
    wit::CallContext { now_ms: chrono::Utc::now().timestamp_millis(), server_url: server_url(), seed }
}

/// One call into a plugin.
pub struct Call {
    pub release: Arc<Release>,
    pub session: Arc<Session>,
    pub imports: Imports,
    pub access: Access,
    pub acting: Acting,
    pub principal: Principal,
    pub what: &'static str,
}

async fn instantiate(pre: &PluginPre<State>) -> Result<Pooled, wasmtime::Error> {
    let mut store = Store::new(&ENGINE, State::new());
    store.limiter(|s| &mut s.limits);
    store.epoch_deadline_callback(|mut s| {
        let t = &mut s.data_mut().time;
        let now = Instant::now();
        let spent = now.duration_since(t.mark).saturating_sub(t.host);
        t.mark = now;
        t.host = Duration::ZERO;
        if spent >= t.left {
            t.left = Duration::ZERO;
            return Err(wasmtime::Error::new(TimeUp));
        }
        t.left -= spent;
        Ok(UpdateDeadline::Continue(1))
    });
    store.set_fuel(CALL_FUEL)?;
    store.set_epoch_deadline(1);
    let plugin = pre.instantiate_async(&mut store).await?;
    Ok(Pooled { store, plugin })
}

/// Explains why a plugin stopped, in plain words.
fn stopped(release: &Release, e: wasmtime::Error) -> WriteError {
    let message = if let Some(r) = e.downcast_ref::<NotAllowed>() {
        r.0.clone()
    } else if e.downcast_ref::<TimeUp>().is_some() {
        TimeUp.to_string()
    } else {
        match e.downcast_ref::<wasmtime::Trap>() {
            Some(wasmtime::Trap::OutOfFuel) => "it did more work than one step is allowed".to_string(),
            Some(wasmtime::Trap::Interrupt) => TimeUp.to_string(),
            Some(wasmtime::Trap::StackOverflow) => "it ran out of stack space".to_string(),
            Some(t) => format!("it crashed ({t})"),
            None if format!("{e:#}").contains("memory") => format!("it used more than {} MB of memory", MAX_MEMORY >> 20),
            None => format!("it crashed ({e:#})"),
        }
    };
    WriteError::PluginFailed { plugin: release.name().to_string(), message }
}

/// A call into one of the plugin's exports.
pub enum Req {
    Generate { generator: String, args: String },
    FormatMany { scalar: String, values: Vec<String>, locale: String },
    Parse { scalar: String, input: String, locale: String },
    InputHint { scalar: String, locale: String },
    IndexKeyMany { scalar: String, values: Vec<String>, lang: Option<String> },
    SummarizeMany { entity: String, objs: Vec<String>, locale: String },
    Migrate { entity: String, from: String, tree: String },
    Call { function: String, args: String },
    ImportChunk { function: String, job: String, cursor: Option<String>, input: String },
    OnBefore(wit::WriteEvent),
    OnAfter(wit::WriteEvent),
    OnAfterBatch(Vec<wit::WriteEvent>),
}

/// What an export returned.
pub enum Resp {
    Json(Result<String, wit::Error>),
    Strings(Vec<Result<String, wit::Error>>),
    Parsed(Result<String, wit::ParseError>),
    Hint(wit::InputHint),
    Keys(Vec<Result<Vec<String>, wit::Error>>),
    Cursor(Result<Option<String>, wit::Error>),
    Step(Result<wit::ImportStep, wit::Error>),
    Done(Result<(), wit::Error>),
}

async fn invoke(p: &Bindings, s: &mut Store<State>, req: Req, context: &wit::CallContext) -> wasmtime::Result<Resp> {
    Ok(match req {
        Req::Generate { generator, args } => Resp::Json(p.call_generate(&mut *s, &generator, context, &args).await?),
        Req::FormatMany { scalar, values, locale } => Resp::Strings(p.call_format_many(&mut *s, &scalar, &values, &locale).await?),
        Req::Parse { scalar, input, locale } => Resp::Parsed(p.call_parse(&mut *s, &scalar, &input, &locale).await?),
        Req::InputHint { scalar, locale } => Resp::Hint(p.call_input_hint(&mut *s, &scalar, &locale).await?),
        Req::IndexKeyMany { scalar, values, lang } => Resp::Keys(p.call_index_key_many(&mut *s, &scalar, &values, lang.as_deref()).await?),
        Req::SummarizeMany { entity, objs, locale } => Resp::Strings(p.call_summarize_many(&mut *s, &entity, &objs, &locale).await?),
        Req::Migrate { entity, from, tree } => Resp::Json(p.call_migrate(&mut *s, &entity, &from, &tree).await?),
        Req::Call { function, args } => Resp::Json(p.call_call(&mut *s, &function, &args).await?),
        Req::ImportChunk { function, job, cursor, input } => {
            Resp::Step(p.call_import_chunk(&mut *s, &function, &job, cursor.as_deref(), &input).await?)
        }
        Req::OnBefore(evt) => Resp::Cursor(p.call_on_before(&mut *s, &evt).await?),
        Req::OnAfter(evt) => Resp::Done(p.call_on_after(&mut *s, &evt).await?),
        Req::OnAfterBatch(evts) => Resp::Done(p.call_on_after_batch(&mut *s, &evts).await?),
    })
}

/// Takes `n` from `left` if that many are left.
fn take(left: &AtomicU64, n: u64) -> bool {
    let mut cur = left.load(Ordering::SeqCst);
    loop {
        let Some(next) = cur.checked_sub(n) else { return false };
        match left.compare_exchange_weak(cur, next, Ordering::SeqCst, Ordering::SeqCst) {
            Ok(_) => return true,
            Err(actual) => cur = actual,
        }
    }
}

/// Takes `n` from `left`, stopping at zero.
fn drain(left: &AtomicU64, n: u64) {
    let mut cur = left.load(Ordering::SeqCst);
    while let Err(actual) = left.compare_exchange_weak(cur, cur.saturating_sub(n), Ordering::SeqCst, Ordering::SeqCst) {
        cur = actual;
    }
}

/// Runs `req` against an instance of `call.release`, inside the limits.
pub async fn run(call: Call, req: Req) -> Result<Resp, WriteError> {
    let Call { release, session, imports, access, acting, principal, what } = call;
    let failed = |m: String| WriteError::PluginFailed { plugin: release.name().to_string(), message: m };
    if !take(&session.calls_left, 1) {
        return Err(failed(format!("more than {TXN_CALLS} calls to plugins were needed for one change")));
    }
    if session.depth.fetch_add(1, Ordering::SeqCst) >= MAX_INSTANCE_DEPTH {
        session.depth.fetch_sub(1, Ordering::SeqCst);
        return Err(failed(format!("plugins called each other more than {MAX_INSTANCE_DEPTH} deep")));
    }
    let _depth = Depth(&session.depth);
    let fuel = CALL_FUEL.min(session.fuel_left.load(Ordering::SeqCst));
    if fuel == 0 {
        return Err(failed("the plugins have done all the work one change is allowed".into()));
    }
    let pre = compiled(&release).await?;
    let key = release.key();
    let mut p = match session.take_instance(&key) {
        Some(p) => p,
        None => instantiate(&pre).await.map_err(|e| stopped(&release, e))?,
    };
    let context = call_context();
    {
        let st = p.store.data_mut();
        st.clock.store(context.now_ms, Ordering::SeqCst);
        st.seed.store(context.seed, Ordering::SeqCst);
        st.time = Timing { left: GUEST_TIME, mark: Instant::now(), host: Duration::ZERO, since: None };
        st.call = Some(CallState {
            release: release.clone(),
            session: session.clone(),
            imports,
            access: access.clone(),
            acting,
            principal,
            what,
            context: context.clone(),
        });
    }
    p.store.set_fuel(fuel).map_err(|e| stopped(&release, e))?;
    p.store.set_epoch_deadline(1);
    let r = invoke(&p.plugin, &mut p.store, req, &context).await;
    let left = p.store.get_fuel().unwrap_or(0);
    let used = fuel.saturating_sub(left);
    drain(&session.fuel_left, used);
    p.store.data_mut().call = None;
    let value = match r {
        Ok(v) => {
            session.give_back(key, p);
            v
        }
        Err(e) => return Err(stopped(&release, e)),
    };
    let poisoned = match &access {
        Access::Write(ctx) => ctx.lock().await.poisoned,
        _ => false,
    };
    if poisoned || session.is_poisoned() {
        return Err(session.poisoned_error());
    }
    Ok(value)
}
