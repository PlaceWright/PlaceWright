use std::f32::consts::TAU;

use super::*;
use crate::mix::{Effect, Voice, Window};

const RATE: u32 = 48_000;

/// A clip of one tone.
fn tone(frequency: f32, seconds: f32) -> Arc<Clip> {
    let frames = (seconds * RATE as f32) as usize;
    let sample = |i| (TAU * frequency * i as f32 / RATE as f32).sin();
    Arc::new(Clip::mono(RATE, (0..frames).map(sample).collect()))
}

/// A clip that says where in it one is: a second from 0 to 1.
fn slope() -> Arc<Clip> {
    Arc::new(Clip::mono(
        1000,
        (0..1000).map(|i| i as f32 / 1000.0).collect(),
    ))
}

fn node(id: u64, kind: Kind) -> Node {
    Node {
        id: NodeId(id),
        kind,
    }
}

fn link(from: u64, to: u64) -> Link {
    Link::plain(NodeId(from), NodeId(to))
}

fn voice(content: &str) -> Voice {
    Voice::of(content)
}

/// A voice, heard by what plays it at once.
fn only(voice: Voice) -> Mix {
    Mix {
        nodes: vec![node(1, Kind::Voice(voice)), node(2, Kind::Output)],
        links: vec![link(1, 2)],
    }
}

fn render(engine: &mut Engine, seconds: f32) -> Vec<f32> {
    let mut out = vec![0.0; (seconds * engine.rate).round() as usize * engine.channels];
    engine.fill(&mut out);
    out
}

fn rms(samples: &[f32]) -> f32 {
    (samples.iter().map(|x| x * x).sum::<f32>() / samples.len().max(1) as f32).sqrt()
}

#[test]
fn a_voice_plays_its_clip_once_and_ends() {
    let mut engine = Engine::new(1000, 1);
    engine.apply(&only(voice("slope")));
    assert_eq!(
        render(&mut engine, 0.1),
        vec![0.0; 100],
        "its clip has not come"
    );
    engine.clip("slope".into(), slope());
    render(&mut engine, 0.028);
    let heard = render(&mut engine, 1.2);
    assert!((heard[500] - 0.5).abs() < 1e-3);
    assert_eq!(heard[1100..], vec![0.0; 100]);
}

#[test]
fn a_voice_goes_faster_loops_a_region_and_jumps_at_a_cue() {
    let mut engine = Engine::new(1000, 1);
    engine.clip("slope".into(), slope());
    let mut one = Voice {
        speed: 2.0,
        looped: true,
        round: [0.2, 0.4],
        ..voice("slope")
    };
    engine.apply(&only(one.clone()));
    let heard = render(&mut engine, 0.512);
    assert!((heard[100] - 0.2).abs() < 1e-3, "{}", heard[100]);
    assert!((heard[150] - 0.3).abs() < 1e-3);
    assert!((heard[250] - 0.3).abs() < 1e-3);
    one.cue = 2;
    one.from = 0.3;
    one.speed = 1.0;
    engine.apply(&only(one));
    let heard = render(&mut engine, 0.128);
    assert!((heard[50] - 0.35).abs() < 1e-3, "{}", heard[50]);
}

#[test]
fn a_voice_starts_and_stops_at_the_mixers_time() {
    let mut engine = Engine::new(1000, 1);
    engine.clip("slope".into(), slope());
    engine.apply(&only(Voice {
        from: 0.5,
        starts: Some(0.2),
        stops: Some(0.3),
        ..voice("slope")
    }));
    let heard = render(&mut engine, 0.4);
    let first = heard.iter().position(|x| *x > 0.0).unwrap();
    let last = heard.iter().rposition(|x| *x > 0.0).unwrap();
    assert_eq!((first, last), (200, 299));
    assert!((heard[250] - 0.55).abs() < 1e-3);
    assert_eq!(engine.time(), 0.512);
}

#[test]
fn a_place_is_heard_from_its_side_and_fades_with_its_gain() {
    let mut engine = Engine::new(RATE, 2);
    engine.clip("tone".into(), tone(440.0, 4.0));
    let mut mix = only(voice("tone"));
    let heard = |engine: &mut Engine, mix: &Mix| {
        engine.apply(mix);
        render(engine, 0.1);
        let out = render(engine, 0.2);
        let side = |at| rms(&out.iter().skip(at).step_by(2).copied().collect::<Vec<_>>());
        [side(0), side(1)]
    };
    mix.links[0].place = Some(Place {
        gain: 1.0,
        direction: [1.0, 0.0, 0.0],
        spread: 0.0,
        muffled: None,
    });
    let [left, right] = heard(&mut engine, &mix);
    assert!(left < 1e-3 && right > 0.4, "{left} {right}");
    mix.links[0].place.as_mut().unwrap().gain = 0.5;
    let [_, half] = heard(&mut engine, &mix);
    assert!((half / right - 0.5).abs() < 0.01);
    mix.links[0].place.as_mut().unwrap().muffled = Some(100.0);
    let [_, muffled] = heard(&mut engine, &mix);
    assert!(muffled < half * 0.4, "{muffled} {half}");
}

#[test]
fn a_mix_goes_through_groups_and_effects_in_order() {
    let mut engine = Engine::new(RATE, 2);
    engine.clip("tone".into(), tone(1000.0, 4.0));
    let effect = |effect| Kind::Effect {
        effect,
        bypass: false,
    };
    // Given out of order, and with a loop of two that hear each other.
    let mix = Mix {
        nodes: vec![
            node(9, Kind::Output),
            node(3, Kind::Sum { gain: 0.5 }),
            node(
                2,
                effect(Effect::Limiter {
                    most: -12.0,
                    release: 0.1,
                }),
            ),
            node(1, Kind::Voice(voice("tone"))),
            node(5, Kind::Sum { gain: 1.0 }),
            node(6, Kind::Sum { gain: 1.0 }),
        ],
        links: vec![link(1, 2), link(2, 3), link(3, 9), link(5, 6), link(6, 5)],
    };
    engine.apply(&mix);
    render(&mut engine, 0.1);
    let loud = rms(&render(&mut engine, 0.5));
    // A tone at a quarter, half of it, in two speakers.
    let wanted = 0.251 * 0.5 * 0.5;
    assert!((loud / wanted - 1.0).abs() < 0.1, "{loud} {wanted}");
}

#[test]
fn a_channel_is_split_off_and_put_in_another() {
    let mut engine = Engine::new(1000, 2);
    let samples = (0..2000).map(|i| if i % 2 == 0 { 0.5 } else { 0.0 });
    let clip = Clip {
        rate: 1000,
        channels: 2,
        samples: samples.collect(),
    };
    engine.clip("left".into(), Arc::new(clip));
    let layout = Layout::Stereo;
    let mix = Mix {
        nodes: vec![
            node(1, Kind::Voice(voice("left"))),
            node(2, Kind::Splitter { layout }),
            node(3, Kind::Mixer { layout }),
            node(4, Kind::Output),
        ],
        links: vec![
            link(1, 2),
            Link {
                channel: Some(Speaker::Left),
                input: Input::Channel(Speaker::Right),
                ..link(2, 3)
            },
            link(3, 4),
        ],
    };
    engine.apply(&mix);
    let heard = render(&mut engine, 0.256);
    assert_eq!(heard[200..202], [0.0, 0.5]);
}

#[test]
fn it_measures_what_it_plays() {
    let mut engine = Engine::new(RATE, 2);
    engine.clip("tone".into(), tone(3000.0, 4.0));
    let mut mix = only(Voice {
        volume: 0.0,
        ..voice("tone")
    });
    mix.nodes.push(node(3, Kind::Voice(voice("tone"))));
    mix.nodes.push(node(
        4,
        Kind::Analyzer {
            window: Window::Medium,
            spectrum: true,
        },
    ));
    mix.links.push(link(3, 4));
    engine.apply(&mix);
    render(&mut engine, 0.5);
    let reading = engine.reading();
    assert_eq!(reading.time, 0.501_333_333_333_333_3);
    for (id, loud) in &reading.loudness {
        assert!(
            (loud - 0.707).abs() < 0.01,
            "{id:?} {loud}, whatever its volume"
        );
    }
    let level = &reading.levels[0];
    assert!((level.peak - 1.0).abs() < 0.01 && (level.rms - 0.707).abs() < 0.01);
    assert_eq!(level.spectrum.len(), 512);
    let (bin, loud) = level
        .spectrum
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .unwrap();
    assert_eq!(bin, 64, "3,000 of 24,000 hertz");
    assert!((loud - 0.707).abs() < 0.02);
}

#[test]
fn a_sudden_stop_leaves_no_step() {
    let mut engine = Engine::new(RATE, 1);
    let clip = Clip::mono(RATE, vec![0.8; RATE as usize]);
    engine.clip("flat".into(), Arc::new(clip));
    engine.apply(&only(voice("flat")));
    render(&mut engine, 0.128);
    engine.apply(&Mix::default());
    let mut heard = vec![0.8];
    heard.extend(render(&mut engine, 0.05));
    let most = heard.windows(2).map(|w| (w[1] - w[0]).abs());
    assert!(most.fold(0.0, f32::max) < 0.05);
    assert_eq!(heard.last(), Some(&0.0));
}

#[test]
fn a_sidechain_ducks_what_it_is_not_in() {
    let mut engine = Engine::new(RATE, 1);
    engine.clip("tone".into(), tone(500.0, 4.0));
    let mut mix = Mix {
        nodes: vec![
            node(
                1,
                Kind::Voice(Voice {
                    volume: 0.05,
                    ..voice("tone")
                }),
            ),
            node(2, Kind::Voice(voice("tone"))),
            node(
                3,
                Kind::Effect {
                    effect: Effect::Compressor {
                        threshold: -20.0,
                        ratio: 50.0,
                        attack: 0.001,
                        release: 0.1,
                        makeup: 0.0,
                    },
                    bypass: false,
                },
            ),
            node(4, Kind::Output),
        ],
        links: vec![link(1, 3), link(3, 4)],
    };
    engine.apply(&mix);
    render(&mut engine, 0.1);
    let alone = rms(&render(&mut engine, 0.2));
    mix.links.push(Link {
        input: Input::Sidechain,
        ..link(2, 3)
    });
    engine.apply(&mix);
    render(&mut engine, 0.1);
    let ducked = rms(&render(&mut engine, 0.2));
    assert!(ducked < alone * 0.2, "{ducked} {alone}");
}
