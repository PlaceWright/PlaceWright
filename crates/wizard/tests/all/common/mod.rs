//! What the wizard's tests share: a folder of their own and a small place of our own.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use placewright_download::{ApiKey, Cache, Catalog, Details, Downloader, Failure, OwnerId, Pace};
use placewright_payments::google_play::stand_in::{self, Google};
use placewright_payments::{Asks, Piece, Provider, Reply, Request, Took};
use placewright_roles::Goods;
use placewright_testkeys::RsaKey;

/// A small place file of our own: a workspace with one part.
pub const SMALL_PLACE: &str = r#"<roblox version="4">
  <Item class="Workspace" referent="RBX0">
    <Properties><string name="Name">Workspace</string></Properties>
    <Item class="Part" referent="RBX1">
      <Properties><string name="Name">Floor</string></Properties>
    </Item>
  </Item>
</roblox>
"#;

/// An empty folder for one test, under the build folder.
pub fn folder(name: &str) -> PathBuf {
    placewright_testkit::process::folder(env!("CARGO_TARGET_TMPDIR"), "wizard", name)
}

/// Writes the small place into a folder.
pub fn small_place(folder: &Path, name: &str) -> PathBuf {
    let path = folder.join(name);
    std::fs::write(&path, SMALL_PLACE).unwrap();
    path
}

/// Writes a small place with one script into a folder.
pub fn place_with_script(folder: &Path, name: &str, source: &str) -> PathBuf {
    let path = folder.join(name);
    let script = format!(
        "  <Item class=\"Script\" referent=\"RBX5\"><Properties><string name=\"Name\">Main</string>\
         <ProtectedString name=\"Source\"><![CDATA[{source}]]></ProtectedString></Properties>\
         </Item>\n  </Item>\n</roblox>"
    );
    let text = SMALL_PLACE.replace("  </Item>\n</roblox>", &script);
    assert_ne!(text, SMALL_PLACE);
    std::fs::write(&path, text).unwrap();
    path
}

/// A runtimes folder of this program's build, as `scripts/fill-runtimes.sh` lays one
/// out. The servers and the browser client's files are a few bytes each: which are
/// there is what matters. The players are a few bytes too, or, with `real_player` on
/// Windows, the Windows one is a small real executable the game's icon can be put on.
pub fn runtimes(folder: &Path, real_player: bool) -> PathBuf {
    use placewright_packager::outputs::{BUILD_FILE, LINUX, NOTICES, WINDOWS};
    let runtimes = folder.join("runtimes");
    std::fs::create_dir_all(runtimes.join(WINDOWS)).unwrap();
    std::fs::create_dir_all(runtimes.join(LINUX)).unwrap();
    std::fs::create_dir_all(runtimes.join("web/pkg")).unwrap();
    let player = runtimes.join(WINDOWS).join("placewright-player.exe");
    if real_player && cfg!(windows) {
        std::fs::copy(
            placewright_testkit::process::small_program(std::env::var_os("SystemRoot")),
            &player,
        )
        .unwrap();
    } else {
        std::fs::write(&player, b"MZ a runtime").unwrap();
    }
    std::fs::write(
        runtimes.join(WINDOWS).join("placewright-server.exe"),
        b"MZ a server",
    )
    .unwrap();
    std::fs::write(
        runtimes.join(LINUX).join("placewright-player"),
        b"\x7fELF a runtime",
    )
    .unwrap();
    std::fs::write(
        runtimes.join(LINUX).join("placewright-server"),
        b"\x7fELF a server",
    )
    .unwrap();
    std::fs::write(runtimes.join("web/index.html"), "<!doctype html>").unwrap();
    std::fs::write(runtimes.join("web/pkg/module.wasm"), b"\0asm").unwrap();
    std::fs::write(runtimes.join(NOTICES), "Licences").unwrap();
    std::fs::write(
        runtimes.join(BUILD_FILE),
        format!("{}\n", placewright_wizard::build::BUILD_ID),
    )
    .unwrap();
    runtimes
}

/// Every file under a folder, from it, with its bytes.
pub fn files(folder: &Path) -> std::collections::BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, at: &Path, into: &mut std::collections::BTreeMap<String, Vec<u8>>) {
        for item in std::fs::read_dir(at).unwrap() {
            let path = item.unwrap().path();
            if path.is_dir() {
                walk(root, &path, into);
            } else {
                let name = path.strip_prefix(root).unwrap().to_string_lossy();
                into.insert(name.replace('\\', "/"), std::fs::read(&path).unwrap());
            }
        }
    }
    let mut all = std::collections::BTreeMap::new();
    walk(folder, folder, &mut all);
    all
}

/// Waits for a wizard's build to end, polling as the window does each frame.
pub fn wait_for_build(wizard: &mut placewright_wizard::Wizard) {
    let started = std::time::Instant::now();
    while wizard.poll_build() {
        assert!(
            started.elapsed() < std::time::Duration::from_secs(300),
            "the build did not end"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// A small place whose decal, sound and script name three assets, 801 to 803.
pub fn place_with_assets(folder: &Path, name: &str) -> PathBuf {
    let path = folder.join(name);
    let text = SMALL_PLACE.replace(
        "    </Item>\n  </Item>\n",
        r#"      <Item class="Decal" referent="RBX2">
        <Properties>
          <Content name="Texture"><url>rbxassetid://801</url></Content>
        </Properties>
      </Item>
      <Item class="Sound" referent="RBX3">
        <Properties>
          <Content name="SoundId"><url>rbxassetid://802</url></Content>
        </Properties>
      </Item>
      <Item class="Texture" referent="RBX4">
        <Properties>
          <Content name="Texture"><url>rbxassetid://6372755229</url></Content>
        </Properties>
      </Item>
    </Item>
    <Item class="Script" referent="RBX5">
      <Properties>
        <string name="Name">Main</string>
        <ProtectedString name="Source"><![CDATA[local mesh = { MeshId = "rbxassetid://803" }]]></ProtectedString>
      </Properties>
    </Item>
  </Item>
"#,
    );
    assert_ne!(text, SMALL_PLACE);
    std::fs::write(&path, text).unwrap();
    path
}

/// A small place whose script keeps ids 811 and 812 in a table it joins, may name
/// 7000001 and 7000002, and makes one id that cannot be told.
pub fn place_with_made_ids(folder: &Path, name: &str) -> PathBuf {
    let path = folder.join(name);
    let script = r#"  <Item class="Script" referent="RBX5">
      <Properties>
        <string name="Name">Main</string>
        <ProtectedString name="Source"><![CDATA[local Sounds = { Hit = 811, Run = 812, None = 0, Two = 813, Three = 814 }
for _, id in Sounds do play("rbxassetid://" .. id) end
sound.SoundId = 7000001
local picture = { Image = 7000002 }
local kept = store:GetAsync("skin")
decal.Texture = "rbxassetid://" .. kept]]></ProtectedString>
      </Properties>
    </Item>
  </Item>
</roblox>"#;
    let text = SMALL_PLACE.replace("  </Item>\n</roblox>", script);
    assert_ne!(text, SMALL_PLACE);
    std::fs::write(&path, text).unwrap();
    path
}

/// A small image of our own.
pub fn png() -> Vec<u8> {
    placewright_pack::image::encode_png(2, 2, &[120; 16]).unwrap()
}

/// A downloader that gives a small image for the ids it is told to, says the others are
/// not there.
pub struct Fake {
    has: Mutex<BTreeSet<u64>>,
    asked: Mutex<Vec<u64>>,
    files: Mutex<BTreeMap<u64, Vec<u8>>>,
    given: AtomicUsize,
    sold: Mutex<BTreeMap<(Goods, u64), Details>>,
    /// The ids looking up fails for, and how.
    refused: Mutex<BTreeMap<u64, Failure>>,
    /// While set, looking a product up waits.
    slow: AtomicBool,
    /// PayPal and the hosts of relays.
    pub servers: placewright_payments::hosts::stand_in::Servers,
}

impl Fake {
    pub fn new(has: &[u64]) -> Arc<Fake> {
        Arc::new(Fake {
            has: Mutex::new(has.iter().copied().collect()),
            asked: Mutex::default(),
            files: Mutex::default(),
            given: AtomicUsize::new(0),
            sold: Mutex::default(),
            refused: Mutex::default(),
            slow: AtomicBool::new(false),
            servers: Default::default(),
        })
    }

    /// Has it give an id from now on.
    pub fn give(&self, id: u64) {
        self.has.lock().unwrap().insert(id);
    }

    /// Has it give an id as these bytes, and not as a picture.
    pub fn give_as(&self, id: u64, bytes: Vec<u8>) {
        self.give(id);
        self.files.lock().unwrap().insert(id, bytes);
    }

    /// Has it know a product or a pass by this name and price.
    pub fn sell(&self, goods: Goods, id: u64, name: &str, robux: u64) {
        let details = Details {
            name: name.to_owned(),
            description: format!("{name}, described."),
            robux: Some(robux),
            icon: None,
        };
        self.sold.lock().unwrap().insert((goods, id), details);
    }

    /// Has what it knows of one name this icon.
    pub fn icon(&self, goods: Goods, id: u64, icon: u64) {
        let mut sold = self.sold.lock().unwrap();
        sold.get_mut(&(goods, id)).unwrap().icon = Some(icon);
    }

    /// Has looking up fail so for this id, whatever is known of it; none as it was.
    pub fn refuse(&self, id: u64, why: Option<Failure>) {
        let mut refused = self.refused.lock().unwrap();
        match why {
            Some(why) => drop(refused.insert(id, why)),
            None => drop(refused.remove(&id)),
        }
    }

    /// Has looking up wait from now on, or no more.
    pub fn hold(&self, slow: bool) {
        self.slow.store(slow, Ordering::SeqCst);
    }

    /// The ids asked for since the last call, in order.
    pub fn take_asked(&self) -> Vec<u64> {
        let mut asked = std::mem::take(&mut *self.asked.lock().unwrap());
        asked.sort_unstable();
        asked
    }

    pub fn given(&self) -> usize {
        self.given.load(Ordering::SeqCst)
    }

    /// The wizard's services with this downloader, a cache of the test's own and a key
    /// kept in memory.
    pub fn services(self: &Arc<Fake>, cache: &Path) -> placewright_wizard::Services {
        placewright_wizard::Services {
            downloader: self.clone(),
            catalog: self.clone(),
            cache: Cache::at(cache.to_owned()),
            keys: Box::new(placewright_wizard::keys::Held::default()),
            secrets: Box::new(placewright_wizard::keys::Held::default()),
            tokens: Box::new(placewright_wizard::keys::Held::default()),
            pace: Pace::default(),
            asks: Arc::new(self.servers.clone()),
            asks_again: std::time::Duration::from_millis(1),
            notes: Some(cache.join("android-notes")),
        }
    }
}

impl Catalog for Fake {
    fn details(
        &self,
        experience: u64,
        goods: Goods,
        id: u64,
        _key: &ApiKey,
    ) -> Result<Details, Failure> {
        assert_eq!(experience, 4321);
        self.asked.lock().unwrap().push(id);
        while self.slow.load(Ordering::SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        if let Some(why) = self.refused.lock().unwrap().get(&id) {
            return Err(why.clone());
        }
        let sold = self.sold.lock().unwrap();
        sold.get(&(goods, id)).cloned().ok_or(Failure::NotFound)
    }
}

impl Downloader for Fake {
    fn download(&self, id: u64, _key: &ApiKey) -> Result<Vec<u8>, Failure> {
        self.asked.lock().unwrap().push(id);
        if !self.has.lock().unwrap().contains(&id) {
            return Err(Failure::NotFound);
        }
        self.given.fetch_add(1, Ordering::SeqCst);
        if let Some(bytes) = self.files.lock().unwrap().get(&id) {
            return Ok(bytes.clone());
        }
        Ok(png())
    }
}

/// Waits for the assets being fetched, polling as the window does each frame.
pub fn wait_for_assets(wizard: &mut placewright_wizard::Wizard) {
    let started = std::time::Instant::now();
    while wizard.poll_assets() {
        assert!(started.elapsed().as_secs() < 60, "it did not end");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// A downloader whose key may have asset 801 alone: the rest are a made-up group's.
pub struct Theirs;
impl Downloader for Theirs {
    fn download(&self, id: u64, _key: &ApiKey) -> Result<Vec<u8>, Failure> {
        match id {
            801 => Ok(png()),
            _ => Err(Failure::NotPermitted(None)),
        }
    }
    fn owner(&self, _id: u64, _key: &ApiKey) -> Result<Option<OwnerId>, Failure> {
        Ok(Some(OwnerId::Group(42)))
    }
    fn group_name(&self, _group: u64, _key: &ApiKey) -> Option<String> {
        Some("Made Up Games".to_owned())
    }
}

/// The keys of a made-up developer at Google: their service account's, and their app's.
pub static ACCOUNT: LazyLock<RsaKey> = LazyLock::new(RsaKey::make);
pub static LICENCE: LazyLock<RsaKey> = LazyLock::new(RsaKey::make);

/// The ids of the two apps that the stand-in of Google Play has.
pub const APPS: [&str; 2] = ["com.studio.mygame", "com.studio.mygame.online"];

/// PayPal and the hosts of relays, with Google beside them.
struct Web {
    servers: placewright_payments::hosts::stand_in::Servers,
    google: Google,
}

impl Asks for Web {
    fn ask(&self, request: &Request) -> Result<Reply, String> {
        match request.address.contains("googleapis.com/") {
            true => self.google.ask(request),
            false => self.servers.ask(request),
        }
    }

    fn send(&self, piece: &Piece<'_>) -> Result<Took, String> {
        self.google.send(piece)
    }
}

/// What a bundle that was really built says of itself, for the stand-in of Google.
fn read_bundle(bytes: &[u8]) -> Option<(String, u32, String)> {
    static READ: AtomicUsize = AtomicUsize::new(0);
    let name = format!("read-{}.aab", READ.fetch_add(1, Ordering::SeqCst));
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let path = path.join(format!("{}-{name}", std::process::id()));
    std::fs::write(&path, bytes).unwrap();
    let info = placewright_apk::read_bundle(&path);
    std::fs::remove_file(&path).unwrap();
    let info = info.ok()?;
    Some((info.id, info.version_code, String::new()))
}

/// The wizard's services with Google among them, and that Google.
pub fn with_google(fake: &Arc<Fake>, cache: &Path) -> (placewright_wizard::Services, Google) {
    let google = Google::new(&APPS, &ACCOUNT.public(), |text| LICENCE.sign_sha1(text));
    google.reads_bundles(read_bundle);
    let web = Web {
        servers: fake.servers.clone(),
        google: google.clone(),
    };
    let mut services = fake.services(cache);
    services.asks = Arc::new(web);
    (services, google)
}

/// PayPal and Google Play.
pub fn both() -> [&'static dyn Provider; 2] {
    ["paypal", "google-play"].map(|name| placewright_payments::provider(name).unwrap())
}

/// The file of the key of the developer's own account, which may change the apps.
pub fn admin_key_file(folder: &Path) -> PathBuf {
    let path = folder.join("wizard-key.json");
    std::fs::write(
        &path,
        stand_in::key_file_of(stand_in::ADMIN, &ACCOUNT.pem()),
    )
    .unwrap();
    path
}

/// The file of the server's service account's key, as Google gives it.
pub fn key_file(folder: &Path) -> PathBuf {
    let path = folder.join("account.json");
    std::fs::write(&path, stand_in::key_file(&ACCOUNT.pem())).unwrap();
    path
}

/// Puts the small Android template of `crates/apk` among the runtimes.
pub fn with_android(runtimes: &Path) {
    use placewright_packager::outputs::{ANDROID, ANDROID_PLAYER};
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../apk/tests/fixtures/template.zip");
    let folder = runtimes.join(ANDROID);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::copy(from, folder.join(ANDROID_PLAYER)).unwrap();
}

/// Keeps a short signing key in a folder, as a long one takes seconds to make, and gives its
/// SHA-256.
pub fn signing_key(folder: &Path) -> String {
    let key = placewright_apk::SigningKey::generate("Game", 2048).unwrap();
    std::fs::create_dir_all(folder).unwrap();
    std::fs::write(folder.join(placewright_apk::PRIVATE_FILE), key.pem()).unwrap();
    key.fingerprints().sha256
}
