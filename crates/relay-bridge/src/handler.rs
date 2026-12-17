//! FRB scheduling on the engine-owned pool; no FRB default runtime is built.
#![forbid(unsafe_code)]
use flutter_rust_bridge::{
    for_generated::{
        BaseAsyncRuntime, BaseCodec, BaseThreadPool, Channel, Executor, NoOpErrorListener,
        Rust2DartMessageTrait, SimpleExecutor, SimpleHandler, TaskContext, TaskInfo,
        TaskRetFutTrait,
    },
    frb,
};
use relay_core::{CoreError, EngineRuntime};
use std::{
    future::Future,
    sync::{Arc, OnceLock},
};

#[frb(ignore)]
struct EngineAsyncRuntime(Arc<EngineRuntime>);

impl BaseAsyncRuntime for EngineAsyncRuntime {
    fn spawn<F>(&self, future: F) -> flutter_rust_bridge::JoinHandle<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        self.0.spawn(future)
    }
}

// All exported calls are sync or async; no unused normal-call pool is allocated.
#[frb(ignore)]
struct InlineThreadPool;
impl BaseThreadPool for InlineThreadPool {
    fn execute<F: FnOnce() + Send + 'static>(&self, job: F) {
        job();
    }
}

type Inner = SimpleExecutor<NoOpErrorListener, InlineThreadPool, EngineAsyncRuntime>;

// Initialization remains fallible: resource exhaustion never requires a panic or
// a second fallback runtime just to report that the engine could not be created.
#[frb(ignore)]
pub struct EngineExecutor(OnceLock<Result<Inner, CoreError>>);

impl EngineExecutor {
    fn inner(&self) -> Result<&Inner, CoreError> {
        self.0
            .get_or_init(|| {
                Ok(SimpleExecutor::new(
                    NoOpErrorListener,
                    InlineThreadPool,
                    EngineAsyncRuntime(EngineRuntime::global()?),
                ))
            })
            .as_ref()
            .map_err(|error| *error)
    }
}

impl Executor for EngineExecutor {
    fn execute_normal<C, F>(&self, info: TaskInfo, task: F)
    where
        C: BaseCodec,
        F: FnOnce(TaskContext) -> Result<C::Message, C::Message> + Send + 'static,
    {
        match self.inner() {
            Ok(inner) => inner.execute_normal::<C, _>(info, task),
            Err(_) => unavailable::<C>(info),
        }
    }
    fn execute_sync<C, F>(&self, _: TaskInfo, task: F) -> C::Message
    where
        C: BaseCodec,
        F: FnOnce() -> Result<C::Message, C::Message>,
    {
        match task() {
            Ok(message) | Err(message) => message,
        }
    }
    fn execute_async<C, F, Fut>(&self, info: TaskInfo, task: F)
    where
        C: BaseCodec,
        F: FnOnce(TaskContext) -> Fut + Send + 'static,
        Fut: Future<Output = Result<C::Message, C::Message>> + TaskRetFutTrait,
    {
        match self.inner() {
            Ok(inner) => inner.execute_async::<C, _, _>(info, task),
            Err(_) => unavailable::<C>(info),
        }
    }
}

fn unavailable<C: BaseCodec>(info: TaskInfo) {
    if let Some(port) = info.port {
        let error: Box<dyn std::any::Any + Send> = Box::new("internal");
        let message = C::encode_panic(&error, &None);
        let _ = Channel::new(port).post(message.into_dart_abi());
    }
}

#[frb(ignore)]
pub type EngineHandler = SimpleHandler<EngineExecutor, NoOpErrorListener>;

// The macro also expands a hidden support struct that callers never name, so the
// generated item is exempt from `missing_docs` (WF-030); the public static below
// documents itself.
flutter_rust_bridge::for_generated::lazy_static! {
    /// The one FRB handler for this library, owning the engine's async pool.
    #[allow(missing_docs)]
    pub static ref FLUTTER_RUST_BRIDGE_HANDLER: EngineHandler = SimpleHandler::new(
        EngineExecutor(OnceLock::new()), NoOpErrorListener,
    );
}
