fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("-V" | "--version") => println!("kounter {}", env!("CARGO_PKG_VERSION")),
        Some("-h" | "--help") => println!(
            "usage: kounter [--version]\n\nKounter's window. Needs the Kounter collector on the session bus."
        ),
        _ => kounter::run(),
    }
}
