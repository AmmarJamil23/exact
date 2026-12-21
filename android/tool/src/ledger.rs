use crate::{Product, Result, Sizes};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Ledger {
    hello: LedgerRow,
    /// Hello built from an app with `delivery.json` (LLP 1172.014). Plain Hello keeps its row.
    pub hello_delivery: LedgerRow,
    reference: LedgerRow,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LedgerRow {
    pub measured: Sizes,
    pub ceiling: Sizes,
}

impl Ledger {
    pub fn read(input: &str) -> Result<Self> {
        let ledger: Self =
            toml::from_str(input).map_err(|error| format!("read android/ledger.toml: {error}"))?;
        for (name, row) in [
            ("hello", &ledger.hello),
            ("hello_delivery", &ledger.hello_delivery),
            ("reference", &ledger.reference),
        ] {
            for (part, limit) in row.ceiling.parts() {
                if limit % 4096 != 0 {
                    return Err(format!(
                        "android/ledger.toml {name}.{part} ceiling {limit} B must be a multiple of 4096 B"
                    ));
                }
            }
            row.measured.check(row.ceiling)?;
        }
        Ok(ledger)
    }

    pub fn row(&self, product: Product) -> &LedgerRow {
        match product {
            Product::Hello => &self.hello,
            Product::Reference => &self.reference,
        }
    }
}
