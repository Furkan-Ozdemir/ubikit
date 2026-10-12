// SPDX-License-Identifier: GPL-3.0-or-later
//! Command-line requests, forwarded to the running instance by GApplication.

#[derive(Debug, PartialEq, Eq)]
pub enum Request {
    Wizard,
    Page(String),
}

impl Request {
    pub fn parse(args: &[String]) -> Request {
        let mut request = Request::Page("hub".into());
        for arg in args {
            if arg == "--wizard" {
                return Request::Wizard;
            }
            if let Some(page) = arg.strip_prefix("--page=") {
                if !page.is_empty() {
                    request = Request::Page(page.to_string());
                }
            }
        }
        request
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parses_pages_and_wizard() {
        assert_eq!(Request::parse(&args(&[])), Request::Page("hub".into()));
        assert_eq!(
            Request::parse(&args(&["--page=keep_awake"])),
            Request::Page("keep_awake".into())
        );
        assert_eq!(
            Request::parse(&args(&["--page="])),
            Request::Page("hub".into())
        );
        assert_eq!(Request::parse(&args(&["--wizard"])), Request::Wizard);
        assert_eq!(
            Request::parse(&args(&["--page=general", "--wizard"])),
            Request::Wizard
        );
    }
}
