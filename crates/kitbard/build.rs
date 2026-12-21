fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // Match Tauri v2 (`tauri-build`): statically link VCRuntime on Windows MSVC while keeping UCRT dynamic,
    // so `kitbard.exe` runs on clean Windows machines without requiring VC++ Redistributable.
    static_vcruntime::metabuild();
}
