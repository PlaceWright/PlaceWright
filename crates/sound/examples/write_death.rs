//! Writes the death sound to a WAV file, to listen to it:
//! `cargo run -p placewright-sound --example write_death -- death.wav`.

fn main() {
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "death.wav".to_owned());
    let clip = placewright_sound::effects::death();
    match std::fs::write(&path, clip.to_wav()) {
        Ok(()) => println!("wrote {path}: {:.2} seconds", clip.seconds()),
        Err(error) => eprintln!("cannot write `{path}`: {error}"),
    }
}
