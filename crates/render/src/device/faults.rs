//! What goes wrong on the device: its first error, kept for the host to be told, and
//! the words of a shader that does not compile.

/// The first error a device reported, kept for the host to be told.
pub(crate) type Faults = std::sync::Arc<std::sync::Mutex<Option<String>>>;

/// A shader made from WGSL `source`. One that does not compile is told in `faults`
/// with the words of why, where the device gives them at once, as natively; the
/// device's own error says only that it did not.
pub(crate) fn shader(
    device: &wgpu::Device,
    label: &str,
    source: &str,
    faults: &Faults,
) -> wgpu::ShaderModule {
    // Natively the device's own error is held back until the words are had: told first,
    // a host that looked in between would be given it instead of them.
    #[cfg(not(target_arch = "wasm32"))]
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    #[cfg(not(target_arch = "wasm32"))]
    let refused = at_once(scope.pop()).flatten();
    if let Some(info) = at_once(module.get_compilation_info()) {
        let errors: Vec<String> = info
            .messages
            .iter()
            .filter(|said| said.message_type == wgpu::CompilationMessageType::Error)
            .map(|said| match said.location {
                Some(at) => format!(
                    "line {} column {}: {}",
                    at.line_number, at.line_position, said.message
                ),
                None => said.message.clone(),
            })
            .collect();
        if !errors.is_empty() {
            if let Ok(mut kept) = faults.lock() {
                *kept = Some(format!(
                    "the {label} shader does not compile: {}",
                    errors.join("; ")
                ));
            }
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    if let (Some(error), Ok(mut kept)) = (refused, faults.lock()) {
        kept.get_or_insert_with(|| error.to_string());
    }
    module
}

/// What `future` gives, if it gives it at once.
fn at_once<T>(future: impl std::future::Future<Output = T>) -> Option<T> {
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    match std::future::Future::poll(std::pin::pin!(future), &mut context) {
        std::task::Poll::Ready(given) => Some(given),
        std::task::Poll::Pending => None,
    }
}

/// The first error `faults` kept, else why the first of the `named` pipelines whose
/// work failed did.
pub(super) fn fault_of(faults: &Faults, named: &[(&str, Option<&str>)]) -> Option<String> {
    if let Some(error) = faults.lock().ok().and_then(|kept| kept.clone()) {
        return Some(error);
    }
    named.iter().find_map(|(name, failed)| {
        failed.map(|why| format!("the {name} pipeline could not be made: {why}"))
    })
}

/// Has `device` keep its first error rather than panic on whichever thread caused it:
/// natively a pipeline's thread, which nothing would then hear from again.
pub(super) fn catch_errors(device: &wgpu::Device) -> Faults {
    let faults = Faults::default();
    let kept = std::sync::Arc::clone(&faults);
    device.on_uncaptured_error(std::sync::Arc::new(move |error: wgpu::Error| {
        if let Ok(mut kept) = kept.lock() {
            kept.get_or_insert_with(|| error.to_string());
        }
    }));
    faults
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::graphics::{Gpu, Graphics, Instance};
    use crate::device::later::{Later, Runner};
    use crate::device::over::over_pipeline;

    /// A pipeline whose shader does not compile, made on a thread as the player makes
    /// them, is told as a fault naming it, and nothing waits on it for ever.
    #[test]
    #[allow(clippy::disallowed_methods, clippy::disallowed_types)]
    fn a_pipeline_that_cannot_be_made_is_a_fault_not_a_wait() {
        let Ok(graphics) = pollster::block_on(Graphics::request(&Instance::new(), Gpu::Low)) else {
            assert!(
                std::env::var_os("PLACEWRIGHT_REQUIRE_GRAPHICS").is_none(),
                "no graphics adapter"
            );
            println!("SKIPPED: no graphics adapter");
            return;
        };
        let device = graphics.device.clone();
        let faults = catch_errors(&device);
        let told = std::sync::Arc::clone(&faults);
        let mut later: Later<wgpu::RenderPipeline> = Later::new(Box::new(move || {
            over_pipeline(
                &device,
                "broken",
                "@vertex fn vertex() -> this is not a shader",
                &[],
                wgpu::TextureFormat::Rgba8Unorm,
                false,
                &told,
            )
        }));
        let thread = std::rc::Rc::new(std::cell::Cell::new(None));
        let started = std::rc::Rc::clone(&thread);
        let runner: Runner = Box::new(move |job| started.set(Some(std::thread::spawn(job))));
        later.start(&runner);
        let thread = thread.take().unwrap();
        // However long the thread takes: once it has ended there must be a fault, and one
        // seen before then must have the words too.
        let fault = loop {
            let ended = thread.is_finished();
            later.poll();
            if let Some(fault) = fault_of(&faults, &[("broken", later.failed())]) {
                break fault;
            }
            assert!(!ended, "the thread ended and would be waited on for ever");
            std::thread::yield_now();
        };
        assert!(
            fault.contains("the broken shader does not compile: line 1"),
            "{fault}"
        );
    }
}
