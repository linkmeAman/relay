pub mod redact;

pub use redact::RedactingMakeWriter;

pub fn init_tracing() {
    let _ = tracing_subscriber::fmt()
        .json()
        .with_writer(RedactingMakeWriter::new(std::io::stdout))
        .try_init();
}
