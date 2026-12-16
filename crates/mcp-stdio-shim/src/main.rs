pub fn shim_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

fn main() {
    eprintln!(
        "mcp-stdio-shim {} (not yet wired; see CRT-024)",
        shim_version()
    );
}

#[cfg(test)]
mod tests {
    use super::shim_version;

    #[test]
    fn shim_version_is_non_empty() {
        assert!(!shim_version().is_empty());
    }
}
