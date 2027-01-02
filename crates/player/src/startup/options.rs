//! The command line: what it may say, and what it asked for.

use std::path::Path;

use placewright_render::{Gpu, Level, Quality};
use placewright_transport::routes::RouteChoice;

pub const USAGE: &str = "usage: placewright-player <place> [--place <id>] [--script <file.luau>]...
                          [--server-script <file.luau>]... [--frames N]
                          [--screenshot <file.png>] [--input <file>] [--fly]
                          [--hidden] [--size <width>x<height>]
                          [--scale <number>] [--locale <id>]
                          [--fullscreen | --windowed] [--gpu best|low|software]
                          [--quality auto|1..10] [--resolution <share>]
                          [--save <folder>] [--keep-window <file>]
                          [--until-input-ends] [--tree <file>]
                          [--loading-screenshot <file.png>] [--timings]
                          [--device-timings] [--unpaced]
                          [--animation <id>=<file.rbxm>]... [--pack <pack>]
                          [--host [--host-address <ip>]]
       placewright-player --join <coordinator> --game-key <file or hex>
                          [the options above but --server-script and --host]
       placewright-player --join <join code> [the same options]
       placewright-player [the options of a place, with no place]

  <place>              a place played alone: a .rbxl or .rbxlx file, or a Rojo
                       project's .project.json or its folder. Without one
                       or --join, the game in this program's pack is played: the
                       pack given with --pack, else the one attached to this
                       program, else the one beside it under its name
                       (MyGame.pwpack beside MyGame.exe)
                       A placewright.toml, or a folder with one, is a whole game: its
                       start place is played, and its players go between its places
  --place <id>         of such a game, the place to play
  --host               also take in friends on the local network: the game's
                       join code is shown in the window's title and printed
  --host-address <ip>  the address friends reach this machine at (default: its
                       address on the local network)
  --join <coordinator> join the game a coordinator serves, such as
                       https://127.0.0.1:50000, or a friend's game by the join
                       code the friend's game shows, such as
                       192.168.1.20:51234/k3vq-9xme-2hdp-7wta
  --game-key <key>     the game key's public half, as hex or a file holding it,
                       which the coordinator must hold. Joining, the player logs
                       in as a guest whose key is kept in the save folder
  --locked-down        join only a coordinator that holds the game key, though it has
                       a domain name with a certificate of its own. One behind a
                       proxy such as Cloudflare is then refused
  --route auto|quic|websocket
                       how to reach the game server: straight to it over QUIC, or
                       over a WebSocket through the coordinator, where a network
                       or a proxy carries no UDP. `auto`, the default, takes QUIC
                       if it gets through; the others are for finding what is
                       wrong
  --script <file>      run this script on the client once its scripts have started
  --server-script <file>
                       run this script on the game server once the place's own
                       scripts have started, before the player joins
  --frames N           close by itself after N frames of the game, counted once
                       the loading screen has gone, for automated checks
  --screenshot <file>  write the last frame to this PNG file; needs --frames, or
                       an --input file that closes the window. With --hidden, a
                       run that cannot join writes its fault screen there
  --loading-screenshot <file>
                       write the loading screen, as it last looked, to this PNG
                       file when it goes: when the game is shown or a fault is
  --timings            print when each step of the load ends, and every frame
                       that takes over 50 ms, to standard error; and what the
                       frames of play cost, at the end and at each `timings` line
                       of --input
  --device-timings     --timings, and what each part of a frame costs the
                       graphics device, where it can measure that
  --input <file>       deliver the timed keyboard and mouse events in this file, on
                       through every place the player is teleported to
  --fly                for development: leave out the default control and camera
                       scripts and look through a free camera instead
  --hidden             do not show the window: for automated checks, which still
                       draw every frame and can take screenshots
  --unpaced            with --hidden, draw the game's frames one after another
                       instead of 60 a second, so a graphics device runs at its
                       full speed while what a frame costs is measured
  --gpu best|low|software
                       draw with the machine's fastest graphics adapter (the
                       default) or, to see how the game runs on a lesser
                       machine, with `low` its least powerful, or with
                       `software` none, but the processor
  --quality auto|1..10 how much detail to draw: a level from 1, the fastest, to 10,
                       all there is, or `auto` (the default) to have it picked by
                       how long frames take to draw. With --hidden the default is
                       10, so a picture taken is the same on any machine
  --resolution <share> draw the world at this share of the window's width and height,
                       from 0.5 to 1, and scale it up, whatever the quality; the
                       interface is always drawn at full size (default: as --quality
                       says)
  --size <w>x<h>       open the window this many pixels wide and high, so a
                       screenshot has a known size (default: 1280x720)
  --scale <number>     show the interface this many times as large, as a display
                       set to that scale does: 1.5 is 150% (default: the
                       display's own, or 1 with --hidden)
  --fullscreen         open filling the screen
  --windowed           open in a window. Without either a packaged game opens as
                       its developer chose, and anything else in a window, as does
                       a run with --host or --size. F11 goes from one to the other
  --keep-window <file> open the window where and as large as this file says, and
                       behind the one that is typed in; and write there where it
                       is as it closes. With no such file it opens as usual
  --until-input-ends   close when standard input ends, for a program that starts this
                       one. A line before the end says that what is printed is still
                       read. Closed by hand, it then ends well though a script failed
  --tree <file>        play the place as it is in this copy of it, which the editor
                       writes, with what was changed there and is not saved
  --locale <id>        the player's language and country, such as de-at, instead of
                       what the system is set to. A hidden run without it is
                       en-us, so its pictures are the same on any machine
  --save <folder>      keep the game's saved data in this folder instead of the
                       user's own application data folder
  --animation <id>=<file>
                       play this animation file, made in Studio, wherever the
                       client loads an animation with this id, such as
                       rbxassetid://1=walk.rbxm
  --secrets <file>     a TOML file of what HttpService:GetSecret gives scripts to
                       send: a table for each, with its value and the domain it
                       may be sent to. For trying a game that is played from a
                       server; a player's own copy has none
  --text-filter <url | file | none>
                       filter what players write through this web service, or by
                       this file of words to hide, one a line, beside the
                       built-in ones, which are hidden without it; none shows
                       text as it is written
  --http-allow-private let HttpService reach this machine and its network too
  --pack <pack>        read the game from this pack: a folder, a .pwpack file
                       or an http:// URL of either. With a place file, only the
                       images and animations are read from it; with neither,
                       the player makes the engine's own pack

  Walk with W, A, S and D or the arrow keys, and jump with Space. Hold the right
  mouse button and move the mouse to turn the camera; the wheel zooms. Escape opens
  the core menu, unless the game hides it.

  With --fly: fly the camera with W, A, S and D, Q for down and E for up. Hold
  Shift to go faster. Hold the right mouse button and move the mouse to look round.";

#[derive(Clone)]
pub struct Options {
    /// The place file played alone, or `None` when joining or playing the game in
    /// the pack.
    pub place: Option<String>,
    /// Which place of the game `place` names is played, if not its start place.
    pub place_id: Option<u64>,
    /// The copy of the place that is played in its stead.
    pub tree: Option<String>,
    /// Whether friends on the local network are taken in too, and the address they
    /// reach this machine at, if not the one found.
    pub host: bool,
    pub host_address: Option<std::net::IpAddr>,
    /// The coordinator to join.
    pub join: Option<String>,
    pub game_key: Option<String>,
    /// Whether the coordinator is trusted by the game key alone.
    pub locked_down: bool,
    /// Which routes to a game server are tried.
    pub route: RouteChoice,
    pub scripts: Vec<String>,
    pub server_scripts: Vec<String>,
    /// What the game server's scripts may reach outside the game.
    pub outside: placewright_web::Settings,
    /// Animation files the client plays, each with the id it answers to.
    pub animations: Vec<(String, String)>,
    pub frames: Option<u64>,
    pub screenshot: Option<String>,
    pub loading_screenshot: Option<String>,
    /// Whether the load's timeline is printed.
    pub timings: bool,
    /// Whether what each part of a frame costs the device is measured too.
    pub device_timings: bool,
    pub input: Option<String>,
    pub fly: bool,
    /// Whether the window is kept off the screen.
    pub hidden: bool,
    /// Whether a hidden window's frames are drawn without keeping a display's pace.
    pub unpaced: bool,
    /// Whether the window opens filling the screen, if that was said.
    pub fullscreen: Option<bool>,
    /// The window's size in pixels, if not the usual one.
    pub size: Option<(u32, u32)>,
    /// The file the window's place on the screen is kept in, for the next run.
    pub keep_window: Option<String>,
    /// Whether the game closes when this process's input ends.
    pub until_input_ends: bool,
    /// The display's scale, if not what the system says.
    pub scale: Option<f64>,
    /// The player's locale.
    pub locale: String,
    /// Which graphics adapter draws.
    pub gpu: Gpu,
    /// How much detail is drawn.
    pub quality: Quality,
    /// What share of the window's width and height the world is drawn at, if not what the
    /// quality says.
    pub resolution: Option<f32>,
    /// Where the game's saved data goes, if not the user's own folder for it.
    pub save: Option<String>,
    /// The client pack to read, if not the engine's own.
    pub pack: Option<String>,
}

/// What share of the window's width and height the world is to be drawn at, if `given` is
/// one it may be.
pub fn share_drawn(given: &str) -> Option<f32> {
    let share = given.parse().ok()?;
    (0.5..=1.0).contains(&share).then_some(share)
}

impl Options {
    /// The file with the copy that is played.
    pub fn copy(&self) -> Option<&Path> {
        self.tree.as_deref().map(Path::new)
    }
}

pub fn parse(args: &[String]) -> Result<Options, String> {
    let mut place = None;
    let mut place_id = None;
    let mut tree = None;
    let mut host = false;
    let mut host_address = None;
    let mut join = None;
    let mut game_key = None;
    let mut locked_down = false;
    let mut route = RouteChoice::Automatic;
    let mut frames = None;
    let mut scripts = Vec::new();
    let mut server_scripts = Vec::new();
    let mut outside = placewright_web::Settings::default();
    let mut animations = Vec::new();
    let mut screenshot = None;
    let mut loading_screenshot = None;
    let mut timings = false;
    let mut device_timings = false;
    let mut input = None;
    let mut fly = false;
    let mut hidden = false;
    let mut unpaced = false;
    let mut size = None;
    let mut keep_window = None;
    let mut until_input_ends = false;
    let mut scale = None;
    let mut locale = None;
    let mut fullscreen = None;
    let mut gpu = Gpu::Best;
    let mut quality = None;
    let mut resolution = None;
    let mut save = None;
    let mut pack = None;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--script" => scripts.push(rest.next().ok_or("`--script` needs a file")?.clone()),
            "--server-script" => {
                server_scripts.push(rest.next().ok_or("`--server-script` needs a file")?.clone());
            }
            "--screenshot" => {
                screenshot = Some(rest.next().ok_or("`--screenshot` needs a file")?.clone());
            }
            "--loading-screenshot" => {
                loading_screenshot = Some(
                    rest.next()
                        .ok_or("`--loading-screenshot` needs a file")?
                        .clone(),
                );
            }
            "--input" => input = Some(rest.next().ok_or("`--input` needs a file")?.clone()),
            "--fly" => fly = true,
            "--timings" => timings = true,
            "--device-timings" => {
                timings = true;
                device_timings = true;
            }
            "--animation" => {
                let (id, file) = placewright_place::animation_flag(rest.next())?;
                animations.push((id.to_owned(), file.to_owned()));
            }
            "--hidden" => hidden = true,
            "--unpaced" => unpaced = true,
            "--fullscreen" => fullscreen = Some(true),
            "--windowed" => fullscreen = Some(false),
            "--gpu" => {
                gpu = match rest.next().map(String::as_str) {
                    Some("best") => Gpu::Best,
                    Some("low") => Gpu::Low,
                    Some("software") => Gpu::Software,
                    _ => return Err("`--gpu` needs `best`, `low` or `software`".to_owned()),
                };
            }
            "--quality" => {
                quality = Some(
                    rest.next()
                        .ok_or("`--quality` needs `auto` or a level from 1 to 10")?
                        .parse()?,
                );
            }
            "--resolution" => {
                const WORDS: &str = "`--resolution` needs a number from 0.5 to 1, such as 0.75";
                let given = rest.next().map(String::as_str);
                resolution = Some(given.and_then(share_drawn).ok_or(WORDS)?);
            }
            "--scale" => {
                const WORDS: &str = "`--scale` needs a number from 0.5 to 8, such as 1.5";
                let given = rest.next().and_then(|given| given.parse::<f64>().ok());
                scale = Some(given.filter(|n| (0.5..=8.0).contains(n)).ok_or(WORDS)?);
            }
            "--locale" => {
                locale = Some(rest.next().ok_or("`--locale` needs a locale's id")?.clone());
            }
            "--size" => {
                let given = rest
                    .next()
                    .ok_or("`--size` needs a size, such as 1280x720")?;
                let pixels = |text: &str| {
                    text.parse::<u32>()
                        .ok()
                        .filter(|&n| (1..=8192).contains(&n))
                };
                size = Some(
                    given
                        .split_once('x')
                        .and_then(|(wide, high)| Some((pixels(wide)?, pixels(high)?)))
                        .ok_or("`--size` needs a size, such as 1280x720")?,
                );
            }
            "--keep-window" => {
                keep_window = Some(rest.next().ok_or("`--keep-window` needs a file")?.clone());
            }
            "--until-input-ends" => until_input_ends = true,
            "--tree" => tree = Some(rest.next().ok_or("`--tree` needs a file")?.clone()),
            "--place" => {
                const WORDS: &str = "`--place` needs the id of a place";
                let id = rest.next().and_then(|id| id.parse().ok());
                place_id = Some(id.ok_or(WORDS)?);
            }
            "--host" => host = true,
            "--host-address" => {
                let text = rest.next().ok_or("`--host-address` needs an IP address")?;
                host_address =
                    Some(text.parse().map_err(|_| {
                        format!("`--host-address` needs an IP address, not `{text}`")
                    })?);
            }
            "--join" => join = Some(rest.next().ok_or("`--join` needs an address")?.clone()),
            "--game-key" => {
                game_key = Some(rest.next().ok_or("`--game-key` needs a key")?.clone());
            }
            "--locked-down" => locked_down = true,
            "--route" => {
                const WORDS: &str = "`--route` needs `auto`, `quic` or `websocket`";
                let given = rest.next().map(String::as_str);
                route = given.and_then(RouteChoice::parse).ok_or(WORDS)?;
            }
            "--save" => save = Some(rest.next().ok_or("`--save` needs a folder")?.clone()),
            "--pack" => pack = Some(rest.next().ok_or("`--pack` needs a pack")?.clone()),
            "--frames" => {
                let text = rest.next().ok_or("`--frames` needs a number")?;
                frames = Some(
                    text.parse()
                        .map_err(|_| format!("`--frames` needs a whole number, not `{text}`"))?,
                );
            }
            flag if placewright_web::Settings::is_flag(flag) => {
                outside.take(flag, |what| {
                    let word = rest.next().cloned();
                    word.ok_or_else(|| format!("`{flag}` needs {what}"))
                })?;
            }
            flag if flag.starts_with('-') => return Err(format!("unknown option `{flag}`")),
            path if place.is_none() => place = Some(path.to_owned()),
            extra => return Err(format!("unexpected argument `{extra}`")),
        }
    }
    if screenshot.is_some() && frames.is_none() && input.is_none() {
        return Err("`--screenshot` needs `--frames` or `--input`, to say which frame".to_owned());
    }
    if frames == Some(0) {
        return Err("`--frames` needs at least one frame".to_owned());
    }
    if host_address.is_some() && !host {
        return Err("`--host-address` goes with `--host`".to_owned());
    }
    if place_id.is_some() && place.is_none() {
        return Err("`--place` needs a placewright.toml, to say which of its places".to_owned());
    }
    match (&place, &join) {
        (Some(_), Some(_)) => {
            return Err("give a place file to play alone or `--join`, not both".to_owned())
        }
        (_, None) if locked_down => return Err("`--locked-down` goes with `--join`".to_owned()),
        (_, None) if game_key.is_some() => return Err("`--game-key` goes with `--join`".to_owned()),
        (None, Some(_)) if !server_scripts.is_empty() => {
            return Err(
                "`--server-script` needs a place file: a server elsewhere runs its own".to_owned(),
            )
        }
        (None, Some(_)) if host => {
            return Err("`--host` plays this game and takes in friends, not `--join`".to_owned())
        }
        _ => {}
    }
    Ok(Options {
        place,
        place_id,
        tree,
        host,
        host_address,
        join,
        game_key,
        locked_down,
        route,
        scripts,
        server_scripts,
        outside,
        animations,
        frames,
        screenshot,
        loading_screenshot,
        timings,
        device_timings,
        input,
        fly,
        hidden,
        unpaced,
        fullscreen,
        size,
        keep_window,
        until_input_ends,
        scale,
        locale: locale.unwrap_or_else(|| match hidden {
            true => "en-us".to_owned(),
            false => crate::startup::locale::system(),
        }),
        gpu,
        // A run no one sees is a check, whose pictures are the same on any machine.
        resolution,
        quality: quality.unwrap_or(if hidden {
            Quality::Fixed(Level::HIGHEST)
        } else {
            Quality::Automatic
        }),
        save,
        pack,
    })
}
