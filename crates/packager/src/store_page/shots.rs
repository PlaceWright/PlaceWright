//! Screenshots of the game as a phone shows it: the player runs the start place with no window,
//! walks a little way, looks round, and takes pictures meanwhile.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use placewright_assets::disk;

use super::pictures;
use crate::outputs::Runtimes;
use crate::project::{Project, DEFAULT_ASSETS};

/// The size of the pictures, and how many of their pixels are one of the game's: so many that
/// what the game shows is as large as on a phone.
const SIZE: &str = "1920x1080";
const SCALE: &str = "2";

/// How long a game may take to start and be played, before it is given up.
const LONGEST: Duration = Duration::from_secs(300);

/// What is done in the game, by the second: see "Recorded input" in the docs. The positions are
/// of a screen of 960 by 540: the stick is at its left, and a finger on the right looks round.
/// The first picture waits until the box of the chat has faded.
const PLAYED: [&str; 32] = [
    "0.1 touchscreen",
    "5 screenshot 1",
    "5.1 touch began 1 132 427",
    "5.2 touch moved 1 132 405",
    "5.3 touch moved 1 132 380",
    "6.6 screenshot 2",
    "6.7 touch began 2 760 230",
    "6.8 touch moved 2 700 230",
    "6.9 touch moved 2 640 230",
    "7 touch moved 2 580 230",
    "8.4 screenshot 3",
    "8.5 touch moved 1 170 400",
    "8.6 touch moved 2 510 240",
    "8.7 touch moved 2 440 240",
    "10 screenshot 4",
    "10.1 touch ended 1 170 400",
    "10.2 touch ended 2 440 240",
    "10.3 touch began 3 760 260",
    "10.4 touch moved 3 660 250",
    "10.5 touch moved 3 560 240",
    "10.6 touch moved 3 460 230",
    "10.7 touch ended 3 460 230",
    "11.4 screenshot 5",
    "11.5 touch began 4 760 260",
    "11.6 touch moved 4 660 265",
    "11.7 touch moved 4 560 270",
    "11.8 touch ended 4 560 270",
    "12.6 screenshot 6",
    "12.7 key down F15",
    "12.8 key up F15",
    "13.5 screenshot 7",
    "13.6 close",
];
const PICTURES: usize = 6;
/// The picture with nothing on it but the world, which goes behind the name on the banner.
const VIEW: &str = "7";

/// Takes everything off the screen that is not the world, at a key that no keyboard has.
const CLEARS: &str = r#"
local GuiService = game:GetService("GuiService")
local Players = game:GetService("Players")
local StarterGui = game:GetService("StarterGui")
game:GetService("UserInputService").InputBegan:Connect(function(input)
	if input.KeyCode ~= Enum.KeyCode.F15 then
		return
	end
	StarterGui:SetCore("TopbarEnabled", false)
	StarterGui:SetCoreGuiEnabled(Enum.CoreGuiType.All, false)
	GuiService.TouchControlsEnabled = false
	game:GetService("ProximityPromptService").Enabled = false
	for _, holder in { Players.LocalPlayer.PlayerGui, workspace } do
		for _, gui in holder:GetDescendants() do
			if gui:IsA("ScreenGui") or gui:IsA("BillboardGui") then
				gui.Enabled = false
			end
		end
	end
end)
"#;

/// A run that ends with this, however it ends.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A folder that goes with this.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Plays the start place and adds the pictures to the page's screenshots, up to as many as
/// there may be. How many were added.
pub fn take(
    project: &Project,
    runtimes: &Runtimes,
    stop: &AtomicBool,
    say: &dyn Fn(&str),
) -> Result<usize, String> {
    let to = project.store_folder();
    let room = pictures::MOST.saturating_sub(pictures::screenshots(&to).len());
    if room == 0 {
        return Err(format!(
            "There are {} screenshots already. Take some away first.",
            pictures::MOST
        ));
    }
    let player = runtimes.player().ok_or_else(|| {
        format!(
            "There is no player to take them with in {}.",
            runtimes.folder.display()
        )
    })?;
    let name = format!("placewright-shots-{}", std::process::id());
    let work = Folder(std::env::temp_dir().join(name));
    let _ = std::fs::remove_dir_all(&work.0);
    disk::make_folder(&work.0)?;
    say("Starting your game");
    let place = with_assets(project, &work.0)?;
    let played = work.0.join("played.txt");
    let lines: Vec<_> = PLAYED
        .iter()
        .map(|line| match line.split_once(" screenshot ") {
            Some((at, number)) => {
                format!("{at} screenshot {}\n", shot(&work.0, number).display())
            }
            None => format!("{line}\n"),
        })
        .collect();
    disk::write(&played, lines.concat().as_bytes())?;
    let clears = work.0.join("clears.luau");
    disk::write(&clears, CLEARS.as_bytes())?;
    let said = work.0.join("said.txt");
    let output = std::fs::File::create(&said).map_err(|error| error.to_string())?;
    let child = Command::new(&player)
        .arg(&place)
        .args(["--hidden", "--windowed", "--size", SIZE, "--scale", SCALE])
        .arg("--script")
        .arg(&clears)
        .arg("--input")
        .arg(&played)
        .arg("--save")
        .arg(work.0.join("save"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(output)
        .spawn()
        .map_err(|error| format!("{} cannot be started: {error}.", player.display()))?;
    let mut running = Running(child);
    let began = Instant::now();
    let mut seen = 0;
    let ended = loop {
        if stop.load(Ordering::Relaxed) {
            return Err("Stopped.".to_owned());
        }
        if let Some(ended) = running.0.try_wait().map_err(|error| error.to_string())? {
            break ended;
        }
        if began.elapsed() > LONGEST {
            return Err("The game took too long to start, so no pictures were taken.".to_owned());
        }
        while seen < PICTURES && shot(&work.0, &(seen + 1).to_string()).is_file() {
            seen += 1;
            say(&format!("Took picture {seen} of {PICTURES}"));
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    if !ended.success() {
        let said = std::fs::read_to_string(&said).unwrap_or_default();
        let last = said.lines().rfind(|line| !line.trim().is_empty());
        return Err(format!(
            "The game could not be played, so no pictures were taken. {}",
            last.unwrap_or_default()
        ));
    }
    say("Making them ready");
    let mut added = 0;
    for number in 1..=PICTURES.min(room) {
        let path = shot(&work.0, &number.to_string());
        if path.is_file() {
            pictures::add_screenshot(&to, &path)?;
            added += 1;
        }
    }
    let view = shot(&work.0, VIEW);
    if view.is_file() {
        pictures::keep_view(&to, &view)?;
    }
    match added {
        0 => Err("The game ended before a picture was taken.".to_owned()),
        added => Ok(added),
    }
}

fn shot(folder: &Path, number: &str) -> PathBuf {
    folder.join(format!("{number}.png"))
}

/// The start place where the player finds the project's assets: where it is, or for a place
/// file, put for this run where they are in a folder beside it. A project folder stays where
/// its files are, and the player finds the assets by the game's own project file.
fn with_assets(project: &Project, work: &Path) -> Result<PathBuf, String> {
    let place = project.place_path(project.start_place());
    let assets = project.assets_folder();
    let folder = placewright_project::is_project(&place);
    if folder || !assets.is_dir() || assets == place.with_file_name(DEFAULT_ASSETS) {
        return Ok(place);
    }
    let to = work.join(place.file_name().unwrap_or_default());
    link(&place, &to)?;
    link_all(&assets, &work.join(DEFAULT_ASSETS))?;
    Ok(to)
}

fn link_all(from: &Path, to: &Path) -> Result<(), String> {
    disk::make_folder(to)?;
    let failed = |error| format!("{} cannot be read: {error}.", from.display());
    for entry in std::fs::read_dir(from).map_err(failed)? {
        let entry = entry.map_err(failed)?;
        let to = to.join(entry.file_name());
        match entry.path().is_dir() {
            true => link_all(&entry.path(), &to)?,
            false => link(&entry.path(), &to)?,
        }
    }
    Ok(())
}

/// The same file at another place, copied where it cannot be on both.
fn link(from: &Path, to: &Path) -> Result<(), String> {
    if std::fs::hard_link(from, to).is_ok() {
        return Ok(());
    }
    std::fs::copy(from, to)
        .map(drop)
        .map_err(|error| format!("{} cannot be copied: {error}.", from.display()))
}
