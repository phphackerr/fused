fn main() -> Result<(), Box<dyn std::error::Error>> {
    fused_compiler::compile("src/App.fused")
}
