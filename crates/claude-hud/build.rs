//! Gives the exe its icon and version.

#[path = "../claude-looks/src/icon.rs"]
mod icon;

fn main() {
    println!("cargo::rerun-if-changed=../claude-looks/src/icon.rs");
    println!("cargo::rerun-if-changed=build.rs");
    let file = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("app.ico");
    std::fs::write(&file, ico(&[16, 24, 32, 48, 64, 256])).unwrap();
    let mut resource = winresource::WindowsResource::new();
    resource.set_icon(file.to_str().unwrap()).set("ProductName", "Claude HUD").set("FileDescription", "Claude HUD");
    // Without the Windows SDK the app only lacks the picture.
    if let Err(e) = resource.compile() {
        println!("cargo::warning=no icon in the exe: {e}");
    }
}

/// An icon file: a list of sizes, then a PNG for each.
fn ico(sizes: &[u32]) -> Vec<u8> {
    let (mut list, mut pictures) = (vec![0, 0, 1, 0, sizes.len() as u8, 0], Vec::new());
    for &size in sizes {
        let mut png = Vec::new();
        let mut e = png::Encoder::new(&mut png, size, size);
        e.set_color(png::ColorType::Rgba);
        e.write_header().unwrap().write_image_data(&icon::drawn(size, true, "")).unwrap();
        // 256 is written as 0.
        list.extend([size as u8, size as u8, 0, 0, 1, 0, 32, 0]);
        list.extend((png.len() as u32).to_le_bytes());
        list.extend(((6 + 16 * sizes.len() + pictures.len()) as u32).to_le_bytes());
        pictures.extend(png);
    }
    list.extend(pictures);
    list
}
