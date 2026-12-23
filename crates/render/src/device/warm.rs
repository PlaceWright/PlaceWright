//! Compiling a browser's pipelines without stopping the page.
//!
//! A browser makes a pipeline in its graphics process. `wgpu` asks for one with
//! `createRenderPipeline`, which returns at once, but the graphics process then works
//! through the shader before anything else, one pipeline after another, and no frame is
//! shown meanwhile. `createRenderPipelineAsync` compiles on other threads, several
//! pipelines at once, and `wgpu` has no way to ask for it.
//!
//! So the work that makes some pipelines is run twice, each time with the device's own
//! functions stood in for. The first time each pipeline it asks for is asked of
//! `createRenderPipelineAsync`, with the very description `wgpu` wrote, and what the work
//! returns, which holds no pipelines, is let go. Once all are compiled the work is run
//! again and each of its calls is given what the first run's was: the same shaders, and
//! the pipelines.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use js_sys::{Function, Object, Promise, Reflect};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

const MODULE: &str = "createShaderModule";
const PIPELINE: &str = "createRenderPipeline";

/// Pipelines being compiled away from the page.
pub(crate) struct Warming {
    device: JsValue,
    modules: Vec<JsValue>,
    /// Each pipeline in the order asked for, once it is compiled or has failed.
    pipelines: Rc<RefCell<Vec<Option<Compiled>>>>,
}

/// A pipeline, or the browser's words for why there is none.
type Compiled = Result<JsValue, String>;

/// A pipeline asked for: which, and its description.
type Asked = (usize, JsValue);

fn call(on: &JsValue, method: &Function, argument: &JsValue) -> Result<JsValue, JsValue> {
    method.call1(on, argument)
}

fn method(on: &JsValue, name: &str) -> Option<Function> {
    Reflect::get(on, &name.into()).ok()?.dyn_into().ok()
}

/// Runs `work` while the device's functions that make shaders and pipelines are these.
fn stand_in<T>(
    device: &JsValue,
    module: impl FnMut(JsValue) -> Result<JsValue, JsValue> + 'static,
    pipeline: impl FnMut(JsValue) -> Result<JsValue, JsValue> + 'static,
    work: impl FnOnce() -> T,
) -> T {
    type Stand = Closure<dyn FnMut(JsValue) -> Result<JsValue, JsValue>>;
    let stands: [(&str, Stand); 2] = [
        (MODULE, Closure::new(module)),
        (PIPELINE, Closure::new(pipeline)),
    ];
    let device: &Object = device.unchecked_ref();
    for (name, stand) in &stands {
        let _ = Reflect::set(device, &(*name).into(), stand.as_ref());
    }
    let made = work();
    // The device's own are its prototype's, seen again once these are gone.
    for (name, _) in &stands {
        let _ = Reflect::delete_property(device, &(*name).into());
    }
    made
}

/// What tells pipelines of one shader apart from another's: the shader and its entries.
fn shader_of(description: &JsValue) -> Option<[JsValue; 4]> {
    let stage = |name: &str| Reflect::get(description, &name.into()).ok();
    let part = |stage: &JsValue, name: &str| match stage.is_object() {
        true => Reflect::get(stage, &name.into()).ok(),
        false => Some(JsValue::UNDEFINED),
    };
    let (vertex, fragment) = (stage("vertex")?, stage("fragment")?);
    Some([
        part(&vertex, "module")?,
        part(&vertex, "entryPoint")?,
        part(&fragment, "module")?,
        part(&fragment, "entryPoint")?,
    ])
}

/// Starts compiling every pipeline `work` makes on `device`. `None` if the device is not
/// the browser's.
pub(crate) fn start<T>(device: &wgpu::Device, work: &dyn Fn() -> T) -> Option<Warming> {
    let device: JsValue = AsRef::<JsValue>::as_ref(device.as_webgpu()?).clone();
    let make_module = method(&device, MODULE)?;
    let compile = method(&device, "createRenderPipelineAsync")?;
    let modules = Rc::new(RefCell::new(Vec::new()));
    let asked: Rc<RefCell<Vec<JsValue>>> = Rc::default();
    let module = {
        let (device, modules) = (device.clone(), Rc::clone(&modules));
        move |description: JsValue| {
            let made = call(&device, &make_module, &description)?;
            modules.borrow_mut().push(made.clone());
            Ok(made)
        }
    };
    let pipeline = {
        let asked = Rc::clone(&asked);
        move |description: JsValue| {
            asked.borrow_mut().push(description);
            Ok(Object::new().into())
        }
    };
    drop(stand_in(&device, module, pipeline, work));

    // The others of one shader wait for the first of them, whose compiled shader the
    // browser keeps: asked for at once, each would compile it again.
    let asked = asked.take();
    let pipelines = Rc::new(RefCell::new(vec![None; asked.len()]));
    let mut shaders: Vec<(Option<[JsValue; 4]>, Vec<Asked>)> = Vec::new();
    for (number, description) in asked.into_iter().enumerate() {
        let shader = shader_of(&description);
        match shaders.iter_mut().find(|(other, _)| *other == shader) {
            Some((_, all)) => all.push((number, description)),
            None => shaders.push((shader, vec![(number, description)])),
        }
    }
    for (_, all) in shaders {
        let (device, compile) = (device.clone(), compile.clone());
        let pipelines = Rc::clone(&pipelines);
        let make = move |(number, description): Asked| {
            let coming = call(&device, &compile, &description).map(Promise::from);
            let pipelines = Rc::clone(&pipelines);
            async move {
                let made = match coming {
                    Ok(coming) => JsFuture::from(coming).await,
                    Err(error) => Err(error),
                };
                pipelines.borrow_mut()[number] = Some(made.map_err(|error| told(&error)));
            }
        };
        let mut all = all.into_iter();
        let first = all.next().map(&make);
        wasm_bindgen_futures::spawn_local(async move {
            if let Some(first) = first {
                first.await;
            }
            for rest in all.map(make) {
                wasm_bindgen_futures::spawn_local(rest);
            }
        });
    }
    Some(Warming {
        device,
        modules: modules.take(),
        pipelines,
    })
}

/// The browser's words for what went wrong.
fn told(error: &JsValue) -> String {
    Reflect::get(error, &"message".into())
        .ok()
        .and_then(|words| words.as_string())
        .unwrap_or_else(|| format!("{error:?}"))
}

impl Warming {
    /// What `work`, the same as was started, makes of the compiled pipelines, or why one
    /// of them could not be compiled. `None` while any still is being.
    pub(crate) fn take<T>(&self, work: &dyn Fn() -> T) -> Option<Result<T, String>> {
        let mut pipelines = VecDeque::new();
        for made in self.pipelines.borrow().iter() {
            match made.as_ref()? {
                Ok(made) => pipelines.push_back(made.clone()),
                Err(why) => return Some(Err(why.clone())),
            }
        }
        let mut modules: VecDeque<_> = self.modules.iter().cloned().collect();
        let next = |all: &mut VecDeque<JsValue>| {
            all.pop_front()
                .ok_or_else(|| JsValue::from("more was made than was started"))
        };
        Some(Ok(stand_in(
            &self.device,
            move |_| next(&mut modules),
            move |_| next(&mut pipelines),
            work,
        )))
    }
}
