use std::io::{Write, stdout};

use a3_protocol::{PROTOCOL, Protocol};
use schemars::schema_for;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut schema = schema_for!(Protocol);
    schema.insert("x-protocol".to_owned(), PROTOCOL.into());
    let mut out = stdout().lock();
    serde_json::to_writer_pretty(&mut out, &schema)?;
    writeln!(out)?;
    Ok(())
}
