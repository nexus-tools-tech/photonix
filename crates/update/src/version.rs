use semver::Version;

pub fn current_app_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

pub fn parse_version(raw: &str) -> Option<Version> {
    Version::parse(raw).ok()
}

pub fn compare_versions(installed: &str, fetched: &str) -> Option<std::cmp::Ordering> {
    let a = parse_version(installed)?;
    let b = parse_version(fetched)?;
    Some(a.cmp(&b))
}

pub fn is_newer_than_installed(fetched: &str) -> bool {
    matches!(
        compare_versions(&current_app_version(), fetched),
        Some(std::cmp::Ordering::Less)
    )
}

pub fn meets_minimum_app_version(required: &str) -> bool {
    match (
        parse_version(&current_app_version()),
        parse_version(required),
    ) {
        (Some(installed), Some(min)) => installed >= min,
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newer_detection() {
        assert!(is_newer_than_installed("99.0.0"));
        assert!(!is_newer_than_installed("0.0.1"));
    }

    #[test]
    fn minimum_version_gate() {
        assert!(meets_minimum_app_version("0.0.1"));
        assert!(!meets_minimum_app_version("99.0.0"));
    }
}
