//! Convert a CDX/CDXML file to SVG: `cargo run --release --example cdx_to_svg in.cdx out.svg`.

fn main() {
    let mut args = std::env::args().skip(1);
    let (Some(input), Some(output)) = (args.next(), args.next()) else {
        eprintln!("usage: cdx_to_svg <in.cdx|in.cdxml> <out.svg>");
        std::process::exit(2);
    };
    let bytes = std::fs::read(&input).expect("read the input");
    let import = if bytes.starts_with(b"VjCD") {
        chembuider_rs::molecule::cdx::read_cdx(&bytes)
    } else {
        chembuider_rs::molecule::cdx::read_cdxml(&String::from_utf8_lossy(&bytes))
    }
    .expect("a CDX or CDXML drawing");
    let mol = import.molecule;
    println!("atoms {} bonds {}", mol.atoms.len(), mol.bonds.len());
    let svg = chembuider_rs::molecule::svg::molecule_to_svg_with(&mol, &Default::default(), &Default::default())
        .expect("something to draw");
    std::fs::write(&output, svg).expect("write the output");
}
