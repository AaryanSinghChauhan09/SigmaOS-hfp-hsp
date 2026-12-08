#![forbid(unsafe_code)]
fn main() {
    match hfp_hsp::controller_state() {
        Some((p, d)) => println!("controller: powered={p} discoverable={d}"),
        None => println!("bluetoothctl unavailable"),
    }
    let devs = hfp_hsp::live_devices();
    println!("devices={}", devs.len());
    for d in &devs {
        println!(
            "{} {} {}",
            d.mac,
            d.name,
            if d.is_headset_candidate() {
                "[headset]"
            } else {
                ""
            }
        );
        for l in hfp_hsp::profile_report(d) {
            println!("  {l}");
        }
    }
}
