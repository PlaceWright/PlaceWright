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
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let info = std::future::Future::poll(
        std::pin::pin!(module.get_compilation_info()),
        &mut std::task::Context::from_waker(std::task::Waker::noop()),
    );
    if let std::task::Poll::Ready(info) = info {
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
    module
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
        let runner: Runner = Box::new(|job| {
            std::thread::spawn(job);
        });
        later.start(&runner);
        let started = std::time::Instant::now();
        let fault = loop {
            later.poll();
            if let Some(fault) = fault_of(&faults, &[("broken", later.failed())]) {
                break fault;
            }
            assert!(
                started.elapsed() < std::time::Duration::from_secs(20),
                "the pipeline's thread was waited on for ever"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        assert!(
            fault.contains("the broken shader does not compile: line 1"),
            "{fault}"
        );
    }
}
