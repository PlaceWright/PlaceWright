//! The `run` command's own checks; clients that join one are in the player's tests.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use std::io::{BufRead, BufReader, Write};

use placewright_http::{CoordinatorUrl, GamePublicKey, HttpsClient};

fn folder(name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("run")
        .join(name);
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

const PLACE: &str = r#"<roblox version="4">
  <Item class="Workspace" referent="RBX0">
    <Properties><string name="Name">Workspace</string></Properties>
  </Item>
</roblox>
"#;

fn place(dir: &Path) -> String {
    let path = dir.join("place.rbxlx");
    std::fs::write(&path, PLACE).unwrap();
    path.to_str().unwrap().to_owned()
}

#[test]
fn plain_http_on_an_address_other_than_this_machines_is_refused() {
    let dir = folder("plain");
    let place = place(&dir);
    let save = dir.join("save");
    let output = Command::new(env!("CARGO_BIN_EXE_placewright-server"))
        .args([
            "run",
            &place,
            "--plain-http",
            "--listen",
            "0.0.0.0:0",
            "--save",
        ])
        .arg(&save)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let err = String::from_utf8(output.stderr).unwrap();
    assert!(
        err.contains("plain HTTP is served only on this machine"),
        "{err}"
    );
    assert!(err.contains("--allow-plain-http-on-network"), "{err}");
    assert!(output.stdout.is_empty(), "it never listened");
}

/// A certificate and its key given as files are served in place of the game key's,
/// and a client that trusts that certificate's key is answered.
#[test]
fn a_certificate_from_files_is_served() {
    let dir = folder("certificate");
    let place = place(&dir);
    let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).unwrap();
    let certificate = rcgen::CertificateParams::new(vec!["localhost".to_owned()])
        .unwrap()
        .self_signed(&key)
        .unwrap();
    std::fs::write(dir.join("cert.pem"), certificate.pem()).unwrap();
    std::fs::write(dir.join("key.pem"), key.serialize_pem()).unwrap();
    let trusted = GamePublicKey(rcgen::PublicKeyData::subject_public_key_info(&key));

    let mut child = Command::new(env!("CARGO_BIN_EXE_placewright-server"))
        .args(["run", &place, "--certificate"])
        .arg(dir.join("cert.pem"))
        .arg("--private-key")
        .arg(dir.join("key.pem"))
        .arg("--save")
        .arg(dir.join("save"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let url = CoordinatorUrl::parse(line.trim().strip_prefix("coordinator ").unwrap()).unwrap();
    let answered = HttpsClient::new(url.clone(), Some(trusted))
        .unwrap()
        .request("GET", "/v1/health", None);
    // The game key was not made: the certificate stands in for it.
    assert!(!dir.join("save").join("game-key.pem").exists());
    let other = GamePublicKey(vec![1, 2, 3]);
    let refused = HttpsClient::new(url, Some(other))
        .unwrap()
        .request("GET", "/v1/health", None);
    writeln!(child.stdin.take().unwrap(), "stop").unwrap();
    assert!(child.wait().unwrap().success());
    let (status, body) = answered.unwrap();
    assert_eq!((status, body.as_slice()), (200, &br#"{"servers":[]}"#[..]));
    assert!(refused.is_err());
}
