//! Sets the version of the program, see `../version.rs`.

#[path = "../version.rs"]
mod version;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../version.rs");
    version::emit();
}
