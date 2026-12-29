//! ducktape: whose turn it is with the process's one headless device.
use crate::WgpuContext;
use parking_lot::{ReentrantMutex, ReentrantMutexGuard};
use std::cell::RefCell;

type Headless = Option<(WgpuContext, wgpu::TextureFormat)>;

// Creating a device takes tens of milliseconds, and benchmarks create a headless
// renderer for every window they open, so the process shares one device until it
// is lost. A static rather than a thread-local: the cached device is never dropped,
// because wgpu's queue reads its own thread-locals on drop and would panic if
// dropped while a thread's thread-locals are being destroyed.
static HEADLESS: ReentrantMutex<RefCell<Headless>> =
    parking_lot::const_reentrant_mutex(RefCell::new(None));

/// This thread's turn with the process's one headless device. Every headless renderer
/// holds one; whatever outlives its renderer and still owns textures of the device holds another.
pub struct HeadlessTurn(ReentrantMutexGuard<'static, RefCell<Headless>>);

impl HeadlessTurn {
    /// Waits until no other thread has the device.
    pub fn take() -> Self {
        Self(HEADLESS.lock())
    }

    /// None while another thread has the device.
    pub fn try_take() -> Option<Self> {
        HEADLESS.try_lock().map(Self)
    }

    pub(crate) fn context(&self) -> anyhow::Result<(WgpuContext, wgpu::TextureFormat)> {
        let mut headless = self.0.borrow_mut();
        if let Some((context, format)) = headless.as_ref()
            && !context.device_lost()
        {
            return Ok((context.clone(), *format));
        }
        let created = WgpuContext::create_headless()?;
        *headless = Some(created.clone());
        Ok(created)
    }
}
