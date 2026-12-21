#[cfg(feature = "protobuf")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::path::Path::new("../../../contracts/protobuf");
    println!("cargo:rerun-if-changed={}", root.display());
    println!("cargo:rerun-if-env-changed=PROTOC");
    let inputs = ["common", "connector", "domain", "intelligence", "workflow"]
        .map(|name| root.join(format!("scheduled/v1/{name}.proto")));
    prost_build::compile_protos(&inputs, &[root])?;
    Ok(())
}

#[cfg(not(feature = "protobuf"))]
fn main() {}
