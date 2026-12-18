fn main() {
    if let Err(error) = fused_compiler::compile("src/App.fused") {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
