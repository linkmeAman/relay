// Rebuild when a migration is added or changed: `sqlx::migrate!` embeds the
// migrations directory at compile time, and Cargo does not track new files in it.
fn main() {
    println!("cargo:rerun-if-changed=migrations");
}
