use regex::{Regex, RegexBuilder};
use std::collections::{HashMap, HashSet};

const MAX_RULE_BYTES: usize = 4096;

#[derive(Debug, Default)]
pub(crate) struct WatchRules {
    exact: HashSet<String>,
    patterns: Vec<Regex>,
    pub errors: HashMap<String, String>,
}

impl WatchRules {
    pub(crate) fn new(rules: &[String]) -> Self {
        let mut matcher = Self::default();
        for rule in rules {
            match compile(rule) {
                Ok((_, Some(pattern))) => matcher.patterns.push(pattern),
                Ok((name, None)) => {
                    matcher.exact.insert(name.to_lowercase());
                }
                Err(error) => {
                    matcher.errors.insert(rule.clone(), error);
                }
            }
        }
        matcher
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.exact.is_empty() && self.patterns.is_empty()
    }

    pub(crate) fn matches(&self, name: &str) -> bool {
        (!self.exact.is_empty() && self.exact.contains(&name.to_lowercase()))
            || self.patterns.iter().any(|pattern| pattern.is_match(name))
    }
}

pub(crate) fn validate(rule: &str) -> Result<String, String> {
    compile(rule).map(|(rule, _)| rule)
}

fn compile(rule: &str) -> Result<(String, Option<Regex>), String> {
    let rule = rule.trim();
    if rule.is_empty() || rule.len() > MAX_RULE_BYTES {
        return Err(format!("Enter a rule of 1–{MAX_RULE_BYTES} bytes."));
    }
    let (normalized, expression) = if let Some(expression) = rule.strip_prefix("regex:") {
        if expression.trim().is_empty() {
            return Err("Enter an expression after regex:.".into());
        }
        (rule.to_owned(), expression.to_owned())
    } else {
        let name = if rule
            .get(rule.len().saturating_sub(4)..)
            .is_some_and(|s| s.eq_ignore_ascii_case(".exe"))
        {
            rule.to_owned()
        } else {
            format!("{rule}.exe")
        };
        if !name.contains(['*', '?']) {
            return Ok((name, None));
        }
        let mut expression = String::from(r"\A");
        let mut rest = name.as_str();
        while let Some(index) = rest.find(['*', '?']) {
            expression.push_str(&regex::escape(&rest[..index]));
            expression.push_str(if rest.as_bytes()[index] == b'*' {
                ".*"
            } else {
                "."
            });
            rest = &rest[index + 1..];
        }
        expression.push_str(&regex::escape(rest));
        expression.push_str(r"\z");
        (name, expression)
    };
    let pattern = RegexBuilder::new(&expression)
        .case_insensitive(true)
        .size_limit(256 * 1024)
        .dfa_size_limit(256 * 1024)
        .build()
        .map_err(|error| {
            error
                .to_string()
                .lines()
                .last()
                .unwrap_or("Invalid expression")
                .to_owned()
        })?;
    Ok((normalized, Some(pattern)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_and_glob_match_entire_executable_names() {
        let matcher = WatchRules::new(&["CMake".into(), "pol_v?.exe".into(), "game[dx]*".into()]);
        for name in ["CMAKE.EXE", "PoL_V7.EXE", "game[dx]stable.exe"] {
            assert!(matcher.matches(name), "{name}");
        }
        for name in ["xcmake.exe", "pol_v12.exe", "pol_v1.exe.old", "gameD.exe"] {
            assert!(!matcher.matches(name), "{name}");
        }
    }

    #[test]
    fn invalid_import_does_not_disable_valid_regex() {
        let rule = r"regex:^pol_v[0-9]+\.exe$";
        let matcher = WatchRules::new(&["regex:[".into(), rule.into()]);
        assert_eq!(validate(rule).unwrap(), rule);
        assert!(matcher.errors.contains_key("regex:["));
        assert!(matcher.matches("POL_V123.exe"));
        assert!(!matcher.matches("pol_va.exe"));
        assert!(validate("regex:").is_err());
        assert!(validate(&"a".repeat(MAX_RULE_BYTES + 1)).is_err());
    }
}
