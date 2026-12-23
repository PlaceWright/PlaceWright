//! The graphics device, made on a thread of its own from the start of the run so the
//! window's first frame does not wait for it, and the threads the renderer makes its
//! pipelines on.
//!
//! The window's surface is made on the thread that runs the window's events, where
//! its handle is to be had; the device is readied to draw to it on the graphics
//! thread.

use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use placewright_render::{Attached, Gpu, Graphics, Instance, Job, Present, Runner, WindowSurface};
use winit::window::Window;

/// What the graphics thread sends.
enum Sent {
    /// What the window's surface is made with, as soon as there is one.
    Instance(Instance),
    /// The device, readied to draw to the window; and when the device was made.
    Attached(Box<Attached>, Instant),
}

/// The graphics device, coming from its thread.
pub struct Coming {
    /// What the window's surface is made with, once the thread has sent it.
    instance: Option<Instance>,
    /// Where the window's surface is sent, until it is.
    surface: Option<Sender<(WindowSurface, [u32; 2])>>,
    sent: Receiver<Result<Sent, String>>,
}

/// The device as [`Coming::take`] finds it.
pub enum Taken {
    /// Not yet made.
    Waiting,
    /// Made and readied to draw to the window, and when the device was made.
    Attached(Box<Attached>, Instant),
}

impl Coming {
    /// Starts making the device of the adapter `gpu` names, to present as `present`
    /// says, able to measure each part of a frame if `timed`.
    pub fn start(gpu: Gpu, present: Present, timed: bool) -> Result<Coming, String> {
        let (surface, given) = mpsc::channel::<(WindowSurface, [u32; 2])>();
        let (send, sent) = mpsc::channel();
        std::thread::Builder::new()
            .name("graphics".to_owned())
            .spawn(move || {
                let instance = Instance::new();
                let _ = send.send(Ok(Sent::Instance(instance.clone())));
                let graphics = if timed {
                    pollster::block_on(Graphics::request_timed(&instance, gpu))
                } else {
                    pollster::block_on(Graphics::request(&instance, gpu))
                };
                let at = Instant::now();
                let graphics = match graphics {
                    Ok(graphics) => graphics,
                    Err(error) => {
                        let _ = send.send(Err(error.to_string()));
                        return;
                    }
                };
                // The run may end before a window opens.
                let Ok((surface, [width, height])) = given.recv() else {
                    return;
                };
                let attached = pollster::block_on(graphics.attach(surface, width, height, present));
                let _ = send.send(
                    attached
                        .map(|attached| Sent::Attached(Box::new(attached), at))
                        .map_err(|error| error.to_string()),
                );
            })
            .map_err(|error| format!("cannot start making the graphics device: {error}"))?;
        Ok(Coming {
            instance: None,
            surface: Some(surface),
            sent,
        })
    }

    /// Takes what the thread has sent, making the surface of `window` once it can.
    pub fn take(&mut self, window: &Arc<Window>) -> Result<Taken, String> {
        loop {
            match self.sent.try_recv() {
                Ok(Ok(Sent::Instance(instance))) => self.instance = Some(instance),
                Ok(Ok(Sent::Attached(attached, at))) => return Ok(Taken::Attached(attached, at)),
                Ok(Err(error)) => return Err(error),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    return Err("the graphics device could not be made".to_owned())
                }
            }
        }
        if let (Some(instance), Some(_)) = (&self.instance, &self.surface) {
            let size = window.inner_size();
            let surface = instance
                .surface(Arc::clone(window))
                .map_err(|error| error.to_string())?;
            if let Some(sender) = self.surface.take() {
                // A thread that has stopped has sent why.
                let _ = sender.send((surface, [size.width, size.height]));
            }
        }
        Ok(Taken::Waiting)
    }
}

/// Runs each of the renderer's jobs on a thread of its own, so pipelines whose
/// shaders the driver compiles are made side by side and away from the frames. A job
/// whose thread cannot be started is run where it is given.
pub fn runner() -> Runner {
    Box::new(|job: Job| {
        let job = Arc::new(Mutex::new(Some(job)));
        let theirs = Arc::clone(&job);
        let take = |job: &Mutex<Option<Job>>| job.lock().ok().and_then(|mut job| job.take());
        let started = std::thread::Builder::new()
            .name("graphics work".to_owned())
            .spawn(move || {
                if let Some(job) = take(&theirs) {
                    job();
                }
            });
        if started.is_err() {
            if let Some(job) = take(&job) {
                job();
            }
        }
    })
}
