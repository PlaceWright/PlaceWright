//! placeload spike. Usage: dump <command> <file>
//!   tree     class and name of every instance, indented
//!   props    every property of the instances that matter, with reflection data
//!   unknown  classes and properties the reflection database does not know
//!   named    every property of each instance with the given name: dump named <file> <name>
//!   time     load time
//!   reflect  what the reflection database holds (no file needed)

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use placeload::{db, load_binary, load_xml};
use rbx_dom_weak::{types::Variant, Instance, WeakDom};
use rbx_reflection::{ClassDescriptor, PropertyDescriptor};
use rbx_xml::DecodePropertyBehavior as B;

static WARN: AtomicUsize = AtomicUsize::new(0);
static OTHER: AtomicUsize = AtomicUsize::new(0);

struct Logger;
impl log::Log for Logger {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }
    fn log(&self, r: &log::Record) {
        if r.level() <= log::Level::Info {
            WARN.fetch_add(1, Ordering::Relaxed);
            println!("LOG {} [{}] {}", r.level(), r.target(), r.args());
        } else {
            OTHER.fetch_add(1, Ordering::Relaxed);
        }
    }
    fn flush(&self) {}
}

fn load(path: &str, behavior: B) -> WeakDom {
    let bytes = std::fs::read(path).expect("read file");
    let r = if path.ends_with(".rbxlx") { load_xml(&bytes, behavior) } else { load_binary(&bytes) };
    match r {
        Ok(d) => d,
        Err(e) => {
            println!("LOAD ERROR {path}: {e}");
            std::process::exit(1);
        }
    }
}

fn find_prop(class: &str, prop: &str) -> Option<(&'static ClassDescriptor<'static>, &'static PropertyDescriptor<'static>)> {
    let mut c = db().classes.get(class)?;
    loop {
        if let Some(p) = c.properties.get(prop) {
            return Some((c, p));
        }
        c = db().classes.get(c.superclass?)?;
    }
}

fn tree(dom: &WeakDom, inst: &Instance, depth: usize, counts: &mut (usize, usize)) {
    for &r in inst.children() {
        let c = dom.get_by_ref(r).unwrap();
        if depth == 0 { counts.0 += 1 } else { counts.1 += 1 }
        println!("{}{} \"{}\"", "  ".repeat(depth), c.class, c.name);
        tree(dom, c, depth + 1, counts);
    }
}

fn short(v: &Variant) -> String {
    let s = format!("{v:?}");
    if s.len() > 300 { format!("{}... ({} chars)", &s[..300], s.len()) } else { s }
}

fn dump_instance(dom: &WeakDom, inst: &Instance) {
    println!("\n=== {} ({})", dom.full_path_of(inst.referent(), "."), inst.class);
    let cd = db().classes.get(inst.class.as_str());
    let props: BTreeMap<&str, &Variant> = inst.properties.iter().map(|(k, v)| (k.as_str(), v)).collect();
    for (name, v) in &props {
        let mut note = String::new();
        match find_prop(&inst.class, name) {
            Some((owner, p)) => {
                let default = cd.and_then(|c| db().find_default_property(c, name));
                let is_default = match default { Some(d) => if d == *v { "=default" } else { "CHANGED" }, None => "no-default" };
                let ref_target = if let Variant::Ref(r) = v {
                    dom.get_by_ref(*r).map(|i| format!(" -> {}", dom.full_path_of(i.referent(), "."))).unwrap_or(" -> null".into())
                } else { String::new() };
                let tags: BTreeSet<_> = p.tags.iter().collect();
                note = format!("[{} {}; db type {:?}; {:?}; tags {:?}; {:?}]{}", owner.name, is_default, p.data_type, p.scriptability, tags, p.kind, ref_target);
            }
            None => note.push_str("[NOT IN DATABASE]"),
        }
        // Referents are random per load; print only whether they are set.
        let value = match v { Variant::Ref(r) => format!("Ref({})", if r.is_some() { "set" } else { "null" }), _ => short(v) };
        println!("  {name}: {:?} = {value}  {note}", v.ty());
    }
}

fn path<'a>(dom: &'a WeakDom, parts: &[&str]) -> Option<&'a Instance> {
    let mut cur = dom.root();
    for p in parts {
        cur = cur.children().iter().map(|r| dom.get_by_ref(*r).unwrap()).find(|i| i.name == *p)?;
    }
    Some(cur)
}

fn main() {
    log::set_logger(&Logger).unwrap();
    log::set_max_level(log::LevelFilter::Trace);
    let args: Vec<String> = std::env::args().collect();
    let cmd = args.get(1).map(String::as_str).unwrap_or("");
    let file = args.get(2).map(String::as_str).unwrap_or("");
    match cmd {
        "tree" => {
            let dom = load(file, B::IgnoreUnknown);
            let mut counts = (0, 0);
            println!("ROOT {} \"{}\"", dom.root().class, dom.root().name);
            tree(&dom, dom.root(), 0, &mut counts);
            println!("COUNTS top-level {} below {} total {}", counts.0, counts.1, counts.0 + counts.1);
        }
        "props" => {
            let dom = load(file, B::IgnoreUnknown);
            let wanted: &[&[&str]] = &[
                &["Workspace"], &["Workspace", "Camera"], &["Workspace", "Baseplate"],
                &["Workspace", "Baseplate", "Texture"], &["Workspace", "SpawnLocation"],
                &["Workspace", "SpawnLocation", "Decal"], &["Workspace", "Terrain"],
                &["Lighting"], &["Lighting", "Sky"], &["Lighting", "Atmosphere"], &["Lighting", "Bloom"],
                &["Lighting", "SunRays"], &["Lighting", "DepthOfField"], &["Players"], &["StarterPlayer"],
            ];
            for w in wanted {
                match path(&dom, w) {
                    Some(i) => dump_instance(&dom, i),
                    None => println!("\n=== MISSING {}", w.join(".")),
                }
            }
        }
        "named" => {
            // dump <named> <file> <name>: every instance with that name.
            let dom = load(file, B::ReadUnknown);
            let want = args.get(3).map(String::as_str).unwrap_or("");
            for i in dom.descendants().filter(|i| i.name == want) {
                dump_instance(&dom, i);
            }
        }
        "unknown" => {
            // For XML, ReadUnknown keeps what IgnoreUnknown drops; binary always keeps unknown properties.
            let dom = load(file, B::ReadUnknown);
            let mut classes = BTreeSet::new();
            let mut unknown_classes = BTreeSet::new();
            let mut unknown_props = BTreeSet::new();
            let mut types = BTreeSet::new();
            let mut nprops = 0;
            for i in dom.descendants().skip(1) {
                classes.insert(i.class.to_string());
                if !db().classes.contains_key(i.class.as_str()) {
                    unknown_classes.insert(i.class.to_string());
                }
                for (k, v) in &i.properties {
                    nprops += 1;
                    types.insert(format!("{:?}", v.ty()));
                    if find_prop(&i.class, k).is_none() {
                        unknown_props.insert(format!("{}.{} ({:?})", i.class, k, v.ty()));
                    }
                }
            }
            println!("database version {:?}, {} classes, {} enums", db().version, db().classes.len(), db().enums.len());
            println!("distinct classes in file: {}", classes.len());
            println!("classes not in database: {unknown_classes:?}");
            println!("property values held: {nprops}");
            println!("properties not in database: {}", unknown_props.len());
            for p in &unknown_props { println!("  {p}"); }
            println!("variant types used: {types:?}");
            if file.ends_with(".rbxlx") {
                let bytes = std::fs::read(file).unwrap();
                match load_xml(&bytes, B::ErrorOnUnknown) {
                    Ok(_) => println!("XML ErrorOnUnknown: loads"),
                    Err(e) => println!("XML ErrorOnUnknown: {e}"),
                }
                let strict = load(file, B::IgnoreUnknown);
                let n: usize = strict.descendants().skip(1).map(|i| i.properties.len()).sum();
                println!("XML IgnoreUnknown holds {n} property values");
            }
        }
        "time" => {
            log::set_max_level(log::LevelFilter::Off);
            let bytes = std::fs::read(file).unwrap();
            let t = Instant::now();
            let _ = db().classes.len();
            println!("database decode (once per process): {:?}", t.elapsed());
            let mut best = std::time::Duration::MAX;
            let mut first = None;
            for _ in 0..50 {
                let t = Instant::now();
                let d = if file.ends_with(".rbxlx") { load_xml(&bytes, B::IgnoreUnknown) } else { load_binary(&bytes) };
                let e = t.elapsed();
                d.unwrap();
                first.get_or_insert(e);
                best = best.min(e);
            }
            println!("{file}: {} bytes, first load {:?}, best of 50 {:?}", bytes.len(), first.unwrap(), best);
        }
        "reflect" => {
            let d = db();
            println!("version {:?}; {} classes; {} enums", d.version, d.classes.len(), d.enums.len());
            let (mut props, mut defaults, mut alias, mut ser_as, mut no_ser, mut migrate) = (0, 0, 0, 0, 0, 0);
            for c in d.classes.values() {
                defaults += c.default_properties.len();
                for p in c.properties.values() {
                    props += 1;
                    match &p.kind {
                        rbx_reflection::PropertyKind::Alias { .. } => alias += 1,
                        rbx_reflection::PropertyKind::Canonical { serialization } => match serialization {
                            rbx_reflection::PropertySerialization::SerializesAs(_) => ser_as += 1,
                            rbx_reflection::PropertySerialization::DoesNotSerialize => no_ser += 1,
                            rbx_reflection::PropertySerialization::Migrate(_) => migrate += 1,
                            _ => {}
                        },
                        _ => {}
                    }
                }
            }
            println!("{props} property descriptors: {alias} aliases, {ser_as} serialize-as, {no_ser} do-not-serialize, {migrate} migrations; {defaults} default values");
            for (c, ps) in [("Part", vec!["size", "Size", "Color", "Color3uint8", "BrickColor", "brickColor", "CFrame", "Position", "Material", "shape", "Shape", "FormFactor", "formFactorRaw"]),
                            ("Texture", vec!["Texture", "TextureContent", "ColorMap", "ColorMapContent", "Color3", "Face"]),
                            ("Lighting", vec!["Technology", "ClockTime", "TimeOfDay", "LightingStyle"]),
                            ("Workspace", vec!["Gravity", "CollisionGroupData", "CollisionGroups", "StreamingEnabled"]),
                            ("Humanoid", vec!["WalkSpeed", "Health", "Health_XML"]),
                            ("Sky", vec!["SkyboxBk", "SkyboxBackContent", "SunTextureId", "SunTextureContent"]),
                            ("Players", vec!["RespawnTime", "MaxPlayers", "MaxPlayersInternal", "PreferredPlayers"]),
                            ("StarterPlayer", vec!["CameraMaxZoomDistance", "CharacterUseJumpPower", "CharacterBreakJointsOnDeath", "AvatarJointUpgrade"]),
                            ("SpawnLocation", vec!["Duration"])] {
                let cd = d.classes.get(c).unwrap();
                let chain: Vec<&str> = d.superclasses_iter(cd).map(|c| c.name).collect();
                println!("\n{c}: tags {:?}; superclasses {:?}", cd.tags, chain);
                for p in ps {
                    match find_prop(c, p) {
                        Some((o, pd)) => println!("  {p}: on {}; {:?}; {:?}; tags {:?}; {:?}; default {:?}", o.name, pd.data_type, pd.scriptability, pd.tags.iter().collect::<BTreeSet<_>>(), pd.kind,
                            d.find_default_property(cd, p).map(short)),
                        None => println!("  {p}: not in database"),
                    }
                }
            }
            for e in ["Material", "NormalId", "PartType", "CameraType", "Technology", "LightingStyle", "GameAvatarType"] {
                match d.enums.get(e) {
                    Some(en) => { let mut it: Vec<_> = en.items.iter().collect(); it.sort_by_key(|x| x.1); it.truncate(8); println!("enum {e}: {} items, first {:?}", en.items.len(), it) }
                    None => println!("enum {e}: not in database"),
                }
            }
        }
        _ => println!("usage: dump tree|props|unknown|time <file> | dump reflect"),
    }
    println!("LOG SUMMARY: {} messages at info/warn/error, {} at debug/trace", WARN.load(Ordering::Relaxed), OTHER.load(Ordering::Relaxed));
}
