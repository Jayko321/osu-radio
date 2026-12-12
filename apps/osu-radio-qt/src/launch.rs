use std::ffi::OsString;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LaunchMode {
    Songs,
    Help,
}

impl LaunchMode {
    pub(crate) fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Self, String> {
        if let Some(arg) = args.into_iter().next() {
            match arg.to_str() {
                Some("--help" | "-h") => return Ok(Self::Help),
                _ => {
                    return Err(format!(
                        "Unknown or repeated argument: {}",
                        arg.to_string_lossy()
                    ));
                }
            }
        }
        Ok(Self::Songs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_help_and_invalid_arguments() {
        assert_eq!(LaunchMode::parse([]), Ok(LaunchMode::Songs));
        assert_eq!(LaunchMode::parse(["-h".into()]), Ok(LaunchMode::Help));
        assert_eq!(LaunchMode::parse(["--help".into()]), Ok(LaunchMode::Help));
        assert!(LaunchMode::parse(["--component-gallery".into()]).is_err());
        assert!(LaunchMode::parse(["--unknown".into()]).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn non_unicode_argument_reports_an_error() {
        use std::os::unix::ffi::OsStringExt;
        assert!(LaunchMode::parse([OsString::from_vec(vec![255])]).is_err());
    }
}
