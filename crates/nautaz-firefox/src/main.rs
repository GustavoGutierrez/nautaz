//! `nautaz-firefox-executor`: started by Nautaz, never by hand (spec 047).

fn main() {
    if let Err(error) = nautaz_firefox::run() {
        eprintln!("nautaz-firefox-executor: {error}");
        std::process::exit(1);
    }
}
