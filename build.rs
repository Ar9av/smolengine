//! Packs the long texts that the program carries, so that they take a third of their room. `smolengine::pack::text` reads them.

fn main() {
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    for file in
        ["GUIDE.md", "guide/look.md", "guide/move.md", "guide/feel.md", "guide/world.md", "guide/physics.md", "src/shader.wgsl"]
    {
        println!("cargo::rerun-if-changed={file}");
        let name = std::path::Path::new(file).file_name().unwrap();
        let text = std::fs::read(file).unwrap_or_else(|e| panic!("{file}: {e}"));
        std::fs::write(out.join(name), miniz_oxide::deflate::compress_to_vec(&text, 10)).unwrap();
    }
}
