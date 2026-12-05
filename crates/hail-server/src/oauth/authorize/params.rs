use std::collections::{BTreeMap, BTreeSet};

use hail_proto::Secret;
use url::form_urlencoded;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Repeated;

#[derive(Debug, Default)]
pub struct Params {
    values: BTreeMap<String, Secret>,
    repeated: BTreeSet<String>,
}

impl Params {
    pub fn parse(text: &str) -> Params {
        let mut params = Params::default();
        for (name, value) in form_urlencoded::parse(text.as_bytes()) {
            let value = Secret::new(value.into_owned());
            if params.values.contains_key(name.as_ref()) {
                params.repeated.insert(name.into_owned());
            } else {
                params.values.insert(name.into_owned(), value);
            }
        }
        params
    }

    pub fn one(&self, name: &str) -> Result<Option<&str>, Repeated> {
        if self.repeated.contains(name) {
            return Err(Repeated);
        }
        Ok(self
            .values
            .get(name)
            .map(Secret::expose)
            .filter(|value| !value.is_empty()))
    }

    pub fn any_repeated(&self) -> bool {
        !self.repeated.is_empty()
    }

    pub fn take(&mut self, name: &str) -> Option<Secret> {
        self.values
            .remove(name)
            .filter(|value| !value.expose().is_empty())
    }

    pub fn into_inputs(self) -> BTreeMap<String, Secret> {
        let mut values = self.values;
        values.retain(|_, value| !value.expose().is_empty());
        values
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_names_are_reported_and_empty_values_count_as_missing() {
        let mut params = Params::parse("a=1&b=&c=x%20y&a=2&d=%2B+");
        assert_eq!(params.one("a"), Err(Repeated));
        assert_eq!(params.one("b"), Ok(None));
        assert_eq!(params.one("c"), Ok(Some("x y")));
        assert_eq!(params.one("missing"), Ok(None));
        assert!(params.any_repeated());
        assert_eq!(
            params.take("d").map(|value| value.expose().to_owned()),
            Some("+ ".to_owned())
        );
        let inputs = params.into_inputs();
        assert_eq!(inputs.keys().collect::<Vec<_>>(), ["a", "c"]);
    }
}
