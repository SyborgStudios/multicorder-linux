//! Trial run of the keyring: `keyring set NAME VALUE`, `keyring get NAME`, `keyring del NAME`.
//! Each run is its own process, so `get` really asks the keyring and not this program's memory.
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["set", name, value] => println!("stored in the keyring: {}", mc_engine::credentials::set(name, value)),
        ["get", name] => println!("{:?} (keyring reachable: {})", mc_engine::credentials::get(name), mc_engine::credentials::persistent()),
        ["del", name] => println!("removed: {}", mc_engine::credentials::set(name, "")),
        _ => eprintln!("usage: keyring set NAME VALUE | get NAME | del NAME"),
    }
}
