//! Serialized background worker for asynchronous saves.
//!
//! Holds only plain Rust data (`Send`), never Godot objects. Jobs run strictly in FIFO order so
//! repeated saves to the same slot never race on `.tmp`/`.bak` files and the newest always wins.

use std::any::Any;
use std::collections::{BTreeMap, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};
use std::thread::{self, JoinHandle};

use upsave::{
    Compression, Error, Format, Header, KeyRing, Limits, Meta, MigrateFn, Migration, Migrations,
    Schema, Type, Value, encode_binary_payload, encode_binary_payload_encrypted,
    encode_dynamic_encrypted, encode_dynamic_with, write_with_backups_encrypted,
    write_with_backups_with,
};

pub struct SaveJob {
    pub id: u64,
    pub raw_path: String,
    pub path: PathBuf,
    pub task: SaveTask,
}

pub struct SaveTarget {
    pub meta: Meta,
    pub keys: Option<KeyRing>,
    pub limits: Limits,
    pub backups: u32,
}

pub enum SaveTask {
    Binary {
        payload: Vec<u8>,
        header: Header,
        target: SaveTarget,
    },
    Json {
        value: Value,
        version: u16,
        schema: Schema,
        compression: Compression,
        target: SaveTarget,
    },
    Failed(Error),
    #[cfg(test)]
    Panic(&'static str),
}

pub struct CompletedSave {
    pub id: u64,
    pub raw_path: String,
    pub outcome: Result<u16, Error>,
}

struct State {
    queue: VecDeque<SaveJob>,
    in_flight: bool,
    completed: VecDeque<CompletedSave>,
    shutting_down: bool,
}

struct Worker {
    state: Mutex<State>,
    cond: Condvar,
    handle: Mutex<Option<JoinHandle<()>>>,
}

static WORKER: OnceLock<Worker> = OnceLock::new();
static NEXT_JOB: AtomicU64 = AtomicU64::new(1);

pub fn next_job_id() -> u64 {
    NEXT_JOB.fetch_add(1, Ordering::Relaxed)
}

fn worker() -> &'static Worker {
    WORKER.get_or_init(|| Worker {
        state: Mutex::new(State {
            queue: VecDeque::new(),
            in_flight: false,
            completed: VecDeque::new(),
            shutting_down: false,
        }),
        cond: Condvar::new(),
        handle: Mutex::new(None),
    })
}

fn ensure_started() -> (&'static Worker, bool) {
    let w = worker();
    let mut handle = w.handle.lock().unwrap_or_else(|e| e.into_inner());
    if handle.is_none() {
        let state = w.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.shutting_down {
            return (w, false);
        }
        drop(state);
        match thread::Builder::new()
            .name("upsave-worker".into())
            .spawn(run_loop)
        {
            Ok(join) => *handle = Some(join),
            Err(_) => return (w, false),
        }
    }
    (w, true)
}

fn run_loop() {
    let w = worker();
    loop {
        let job = {
            let mut state = w.state.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if let Some(job) = state.queue.pop_front() {
                    state.in_flight = true;
                    break Some(job);
                }
                if state.shutting_down {
                    break None;
                }
                state = w.cond.wait(state).unwrap_or_else(|e| e.into_inner());
            }
        };
        let Some(job) = job else { return };
        let outcome = run_task_guarded(job.task, &job.path);
        let mut state = w.state.lock().unwrap_or_else(|e| e.into_inner());
        state.in_flight = false;
        state.completed.push_back(CompletedSave {
            id: job.id,
            raw_path: job.raw_path,
            outcome,
        });
        w.cond.notify_all();
    }
}

fn run_task_guarded(task: SaveTask, path: &Path) -> Result<u16, Error> {
    match catch_unwind(AssertUnwindSafe(|| run_task(task, path))) {
        Ok(outcome) => outcome,
        Err(payload) => Err(Error::Encode(format!(
            "background save panicked: {}",
            panic_message(payload.as_ref())
        ))),
    }
}

fn panic_message(payload: &(dyn Any + Send)) -> &str {
    payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("unknown panic")
}

pub fn run_task(task: SaveTask, path: &Path) -> Result<u16, Error> {
    let (version, bytes, target) = match task {
        SaveTask::Failed(error) => return Err(error),
        #[cfg(test)]
        SaveTask::Panic(msg) => panic!("{msg}"),
        SaveTask::Binary {
            payload,
            header,
            target,
        } => {
            let bytes = match &target.keys {
                Some(keys) => encode_binary_payload_encrypted(
                    &payload,
                    &target.meta,
                    &header,
                    keys,
                    &target.limits,
                )?,
                None => encode_binary_payload(&payload, &target.meta, &header, &target.limits)?,
            };
            (header.schema_version, bytes, target)
        }
        SaveTask::Json {
            value,
            version,
            schema,
            compression,
            target,
        } => {
            let chain = encode_only_chain(version, schema)?;
            let bytes = match &target.keys {
                Some(keys) => encode_dynamic_encrypted(
                    &value,
                    &target.meta,
                    Format::Json,
                    compression,
                    &chain,
                    keys,
                    &target.limits,
                )?,
                None => encode_dynamic_with(
                    &value,
                    &target.meta,
                    Format::Json,
                    compression,
                    &chain,
                    &target.limits,
                )?,
            };
            (version, bytes, target)
        }
    };
    match target.keys.as_ref() {
        Some(keys) => {
            write_with_backups_encrypted(path, &bytes, target.backups, keys, &target.limits)?
        }
        None => write_with_backups_with(path, &bytes, target.backups, &target.limits)?,
    }
    Ok(version)
}

/// Builds a `Migrations` chain holding only the latest schema for worker-side JSON encoding.
fn encode_only_chain(version: u16, schema: Schema) -> Result<Migrations, Error> {
    let mut list = Vec::with_capacity(version as usize);
    for v in 1..=version {
        let s = if v == version {
            schema.clone()
        } else {
            Schema {
                root: Type::Bool,
                types: BTreeMap::new(),
            }
        };
        list.push(Migration {
            version: v,
            name: String::new(),
            schema: s,
            destructive: false,
            migrate: (v > 1).then(|| Box::new(|_| Err("unused".into())) as MigrateFn),
        });
    }
    Migrations::new(list)
}

/// Queues `job` on the worker, or runs it synchronously if `sync_only`, the thread cannot start,
/// or the worker is stopping.
pub fn enqueue(job: SaveJob, sync_only: bool) {
    let (w, started) = if sync_only {
        (worker(), false)
    } else {
        ensure_started()
    };
    enqueue_on(w, started, job);
}

fn enqueue_on(w: &Worker, started: bool, job: SaveJob) {
    let mut state = w.state.lock().unwrap_or_else(|e| e.into_inner());
    if !started || state.shutting_down {
        while state.in_flight || !state.queue.is_empty() {
            state = w.cond.wait(state).unwrap_or_else(|e| e.into_inner());
        }
        drop(state);
        let outcome = run_task_guarded(job.task, &job.path);
        let mut state = w.state.lock().unwrap_or_else(|e| e.into_inner());
        state.completed.push_back(CompletedSave {
            id: job.id,
            raw_path: job.raw_path,
            outcome,
        });
        return;
    }
    state.queue.push_back(job);
    w.cond.notify_all();
}

/// Waits until all queued and in-flight background saves finish on disk.
pub fn flush_all() {
    let Some(w) = WORKER.get() else { return };
    let mut state = w.state.lock().unwrap_or_else(|e| e.into_inner());
    while state.in_flight || !state.queue.is_empty() {
        state = w.cond.wait(state).unwrap_or_else(|e| e.into_inner());
    }
}

pub fn has_pending() -> bool {
    WORKER.get().is_some_and(|w| {
        let state = w.state.lock().unwrap_or_else(|e| e.into_inner());
        state.in_flight || !state.queue.is_empty() || !state.completed.is_empty()
    })
}

pub fn pop_completed() -> Option<CompletedSave> {
    let w = WORKER.get()?;
    let mut state = w.state.lock().unwrap_or_else(|e| e.into_inner());
    state.completed.pop_front()
}

/// Drains all queued saves on disk, joins the worker, resets state for reload, and returns
/// any completions not yet delivered.
pub fn shutdown() -> Vec<CompletedSave> {
    let Some(w) = WORKER.get() else {
        return Vec::new();
    };
    let handle = {
        let mut handle = w.handle.lock().unwrap_or_else(|e| e.into_inner());
        {
            let mut state = w.state.lock().unwrap_or_else(|e| e.into_inner());
            state.shutting_down = true;
            w.cond.notify_all();
        }
        handle.take()
    };
    if let Some(handle) = handle {
        let _ = handle.join();
    }
    let mut state = w.state.lock().unwrap_or_else(|e| e.into_inner());
    state.in_flight = false;
    state.shutting_down = false;
    state.completed.drain(..).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    static TEST_LOCK: Mutex<()> = Mutex::new(());

    fn job(id: u64, task: SaveTask) -> SaveJob {
        SaveJob {
            id,
            raw_path: format!("slot_{id}.sav"),
            path: PathBuf::from(format!("slot_{id}.sav")),
            task,
        }
    }

    #[test]
    fn worker_recovers_from_panic_and_continues_queue() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let id1 = next_job_id();
        let id2 = next_job_id();
        enqueue(job(id1, SaveTask::Panic("boom")), false);
        enqueue(
            job(id2, SaveTask::Failed(Error::Encode("after".into()))),
            false,
        );
        flush_all();

        let mut got = BTreeMap::new();
        while let Some(done) = pop_completed() {
            got.insert(done.id, done.outcome);
        }
        assert!(matches!(
            got.get(&id1),
            Some(Err(Error::Encode(m))) if m.contains("boom")
        ));
        assert!(matches!(
            got.get(&id2),
            Some(Err(Error::Encode(m))) if m == "after"
        ));
        assert!(!has_pending());
    }

    #[test]
    fn failed_thread_spawn_runs_synchronously_without_panicking() {
        let local = Worker {
            state: Mutex::new(State {
                queue: VecDeque::new(),
                in_flight: false,
                completed: VecDeque::new(),
                shutting_down: false,
            }),
            cond: Condvar::new(),
            handle: Mutex::new(None),
        };
        let id = next_job_id();
        enqueue_on(&local, false, job(id, SaveTask::Failed(Error::WrongMagic)));
        let done = local.state.lock().unwrap().completed.pop_front().unwrap();
        assert_eq!(done.id, id);
        assert!(matches!(done.outcome, Err(Error::WrongMagic)));
    }

    #[test]
    fn shutdown_resets_worker_so_saves_work_after_reload() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let id1 = next_job_id();
        enqueue(job(id1, SaveTask::Failed(Error::WrongMagic)), false);
        let undelivered = shutdown();
        assert!(undelivered.iter().any(|c| c.id == id1));

        let id2 = next_job_id();
        enqueue(job(id2, SaveTask::Failed(Error::HeaderCorrupted)), false);
        flush_all();
        let mut found = false;
        while let Some(done) = pop_completed() {
            if done.id == id2 {
                assert!(matches!(done.outcome, Err(Error::HeaderCorrupted)));
                found = true;
            }
        }
        assert!(found);
    }
}
