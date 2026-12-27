use std::path::PathBuf;

const SHADER: &str = "src/overlay/panel.wgsl";

fn main() {
    println!("cargo::rerun-if-changed={SHADER}");
    let source = std::fs::read_to_string(SHADER).expect("the overlay shader exists");
    let module = naga::front::wgsl::parse_str(&source).unwrap_or_else(|error| panic!("{}", error.emit_to_string(&source)));
    let info = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty()).validate(&module).expect("the overlay shader is valid");
    let options = naga::back::spv::Options { lang_version: (1, 0), ..Default::default() };
    let words = naga::back::spv::write_vec(&module, &info, &options, None).expect("the overlay shader compiles");
    let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
    let output = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR")).join("panel.spv");
    std::fs::write(output, bytes).expect("the compiled overlay shader is saved");
}
