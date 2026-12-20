use std::io::{self, BufRead};
fn main() -> anyhow::Result<()> {
    let path = std::env::args()
        .nth(1)
        .ok_or_else(|| anyhow::anyhow!("DB"))?;
    for line in io::stdin().lock().lines() {
        println!("{}", malakt_mobile::request(&path, &line?));
    }
    Ok(())
}
