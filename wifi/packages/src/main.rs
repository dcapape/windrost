//! Writes the `.inf` files.

use wifi_packages::{ALL, Driver, find};

fn main() -> std::io::Result<()> {
    for (driver, ids) in ALL.iter().zip(find()) {
        std::fs::write(driver.path(), Driver::write(&ids, driver))?;
        println!(
            "{}: {} PCI, {} USB",
            driver.name,
            ids[0].len(),
            ids[1].len()
        );
    }
    Ok(())
}
