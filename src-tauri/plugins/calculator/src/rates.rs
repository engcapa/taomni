use chrono::{NaiveDate, Utc};
use roxmltree::{Document, Node, ParsingOptions};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const ENVELOPE: &str = "http://www.gesmes.org/xml/2002-08-01";
const RATES: &str = "http://www.ecb.int/vocabulary/2002-08-01/eurofxref";
const BUNDLED_DATE: &str = "2026-11-30";
const MAX_FEED: usize = 16 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    schema: u8,
    pub date: String,
    base: String,
    rates: BTreeMap<String, String>,
}

impl Snapshot {
    pub fn usable(&self) -> bool {
        self.schema == 1
            && self.base == "EUR"
            && valid_date(&self.date)
            && (2..=64).contains(&self.rates.len())
            && self.rates.get("EUR").is_some_and(|rate| rate == "1")
            && self.rates.contains_key("USD")
            && self
                .rates
                .iter()
                .all(|(currency, rate)| valid_currency(currency) && valid_rate(rate))
    }

    pub fn parse(xml: &str) -> Result<Self, &'static str> {
        if xml.len() > MAX_FEED {
            return Err("ECB feed exceeds the size limit");
        }
        let doc = Document::parse_with_options(
            xml,
            ParsingOptions {
                nodes_limit: 256,
                ..Default::default()
            },
        )
        .map_err(|_| "ECB feed is not valid XML")?;
        let root = doc.root_element();
        if !root.has_tag_name((ENVELOPE, "Envelope")) {
            return Err("ECB feed is missing its envelope");
        }
        let daily = cube(cube(root)?)?;
        let date = daily
            .attribute("time")
            .ok_or("ECB feed has no reference date")?;
        let mut rates = BTreeMap::from([("EUR".into(), "1".into())]);
        for row in daily.children().filter(Node::is_element) {
            let (Some(currency), Some(rate)) = (row.attribute("currency"), row.attribute("rate"))
            else {
                return Err("ECB feed has an incomplete quote");
            };
            if !row.has_tag_name((RATES, "Cube"))
                || rates.insert(currency.into(), rate.into()).is_some()
            {
                return Err("ECB feed has an invalid or duplicate quote");
            }
        }
        let result = Self {
            schema: 1,
            date: date.into(),
            base: "EUR".into(),
            rates,
        };
        if !result.usable() {
            return Err("ECB feed has invalid rates or an unsupported reference date");
        }
        Ok(result)
    }
}

fn cube<'doc, 'xml>(node: Node<'doc, 'xml>) -> Result<Node<'doc, 'xml>, &'static str> {
    let mut cubes = node
        .children()
        .filter(|child| child.has_tag_name((RATES, "Cube")));
    let result = cubes.next().ok_or("ECB feed has no reference rates")?;
    if cubes.next().is_some() {
        return Err("ECB feed has multiple daily records");
    }
    Ok(result)
}

fn valid_date(date: &str) -> bool {
    NaiveDate::parse_from_str(date, "%Y-%m-%d").is_ok_and(|parsed| {
        parsed.format("%Y-%m-%d").to_string() == date
            && date >= BUNDLED_DATE
            && parsed <= Utc::now().date_naive()
    })
}

fn valid_currency(currency: &str) -> bool {
    currency.len() == 3 && currency.bytes().all(|byte| byte.is_ascii_uppercase())
}

fn valid_rate(rate: &str) -> bool {
    let digits = |value: &str| {
        (1..=12).contains(&value.len()) && value.bytes().all(|byte| byte.is_ascii_digit())
    };
    let format = rate.split_once('.').map_or_else(
        || digits(rate),
        |(whole, fraction)| digits(whole) && digits(fraction),
    );
    format && rate.bytes().any(|byte| matches!(byte, b'1'..=b'9'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preferences::Store;

    #[test]
    fn verifies_publisher_structure_and_preserves_the_last_success_on_rejection() {
        let xml = format!(
            "<g:Envelope xmlns:g='{ENVELOPE}' xmlns='{RATES}'><Cube><Cube time='{BUNDLED_DATE}'><Cube currency='USD' rate='1.0894'/><Cube currency='JPY' rate='173.91'/></Cube></Cube></g:Envelope>"
        );
        let profile = tempfile::tempdir().unwrap();
        let store = Store::new(profile.path().into());
        store.accept_rates(&xml, || Ok(())).unwrap();
        let first = store.read_rates().unwrap();
        assert_eq!(first["rates"]["USD"], "1.0894");
        for bad in [
            xml.replace("1.0894", "abc"),
            xml.replace("1.0894", "0.000"),
            xml.replace("JPY", "USD"),
            xml.replace(BUNDLED_DATE, "2000-01-01"),
            xml.replace(BUNDLED_DATE, "2026-11-31"),
            xml.replace(RATES, "https://invalid.example"),
            format!("<!DOCTYPE rates>{xml}"),
        ] {
            assert!(store.accept_rates(&bad, || Ok(())).is_err());
            assert_eq!(
                Store::new(profile.path().into()).read_rates().unwrap(),
                first
            );
        }
    }
}
