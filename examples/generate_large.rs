//! Generate the 35M / 41M row stress case without holding either file in RAM.
//! Run with 1000 units for the full scale, or 1 for a quick correctness check.
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use anyhow::{Context, Result, ensure};

const HEADER: &[u8] = b"store,region,amount,channel,payment,product,day,service,tax,currency,unit,category,quantity,batch,invoice,state,source,mode,slot,carrier,version,memo\n";
// Positions 0, 6, 1, 13, 18 form an eight-digit composite key.
const LINE: &[u8] = b"000,0,129.90,web,prepaid,tea-filter,00,standard,6.00,CNY,box,kitchen,1,0,received,posted,local,retail,0,express,v1,";
const TOKENS: [&[u8]; 5] = [b"000", b",00,", b",0,129", b",1,0,", b",0,express"];

fn generate(path: &Path, units: u64, new: bool) -> Result<()> {
    let mut out = BufWriter::with_capacity(1024 * 1024, File::create_new(path)?);
    out.write_all(HEADER)?;
    let mut line = [b'x'; 250];
    line[..LINE.len()].copy_from_slice(LINE);
    let [store, day, region, batch, slot] =
        TOKENS.map(|token| LINE.windows(token.len()).position(|s| s == token).unwrap());
    let digits = [
        store,
        store + 1,
        store + 2,
        day + 1,
        day + 2,
        region + 1,
        batch + 3,
        slot + 1,
    ];
    let original = units * 35_000;
    let total = if new { units * 41_000 } else { original };
    for n in 0..total {
        // Reverse input order on side B and update one amount in every 100.
        let id = if new { total - n - 1 } else { n };
        let mut value = id;
        for &offset in digits.iter().rev() {
            line[offset] = b'0' + (value % 10) as u8;
            value /= 10;
        }
        line[region + 4] = if new && id % 100 == 0 { b'4' } else { b'2' };
        let len = if id >= original {
            250
        } else {
            228 + usize::from(id % 7 < 4)
        };
        out.write_all(&line[..len - 1])?;
        out.write_all(b"\n")?;
    }
    out.flush()?;
    Ok(())
}

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let dir = args
        .next()
        .context("usage: generate_large DIR UNITS (1..=1000)")?;
    let units: u64 = args
        .next()
        .and_then(|v| v.to_str()?.parse().ok())
        .context("missing unit count")?;
    ensure!(
        (1..=1000).contains(&units) && args.next().is_none(),
        "expected 1..=1000 units"
    );
    let dir = Path::new(&dir);
    std::fs::create_dir_all(dir)?;
    let (a, b) = (dir.join("before.csv"), dir.join("after.csv"));
    ensure!(
        !a.try_exists()? && !b.try_exists()?,
        "output already exists"
    );
    generate(&a, units, false)?;
    generate(&b, units, true)?;
    println!(
        "expected added={} changed={} unchanged={}",
        6_000 * units,
        350 * units,
        34_650 * units
    );
    Ok(())
}
