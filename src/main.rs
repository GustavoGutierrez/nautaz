// The entry logic lives in the library (`nautaz::entry`) so that the Windows `nautaz.dll`
// loaded by CEF's bootstrap executables runs the same code (spec 028).
fn main() {
    std::process::exit(nautaz::entry::run())
}
