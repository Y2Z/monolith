//  ██████╗  █████╗ ███████╗███████╗██╗███╗   ██╗ ██████╗
//  ██╔══██╗██╔══██╗██╔════╝██╔════╝██║████╗  ██║██╔════╝
//  ██████╔╝███████║███████╗███████╗██║██╔██╗ ██║██║  ███╗
//  ██╔═══╝ ██╔══██║╚════██║╚════██║██║██║╚██╗██║██║   ██║
//  ██║     ██║  ██║███████║███████║██║██║ ╚████║╚██████╔╝
//  ╚═╝     ╚═╝  ╚═╝╚══════╝╚══════╝╚═╝╚═╝  ╚═══╝ ╚═════╝

#[cfg(test)]
mod passing {
    use monolith::browser::{blood_proxy_arguments, is_blood};
    use std::ffi::OsString;
    use std::path::Path;

    #[test]
    fn detects_blood_executable() {
        assert!(is_blood(Path::new("/home/user/.local/bin/blood-browser")));
        assert!(is_blood(Path::new("/usr/local/bin/Blood-Browser")));
        assert!(is_blood(Path::new("blood-browser.exe")));
        assert!(is_blood(Path::new("/tmp/blood-browser-linux-x64")));
    }

    #[test]
    fn translates_proxy_environment() {
        assert_eq!(
            blood_proxy_arguments(
                Some(" http://127.0.0.1:8080 "),
                Some("https://127.0.0.1:8443"),
                Some(
                    "example.com, .internal.test, *.skip.test, 127.0.0.1, example.com:8080, http://url.test, [::1]"
                )
            ),
            Ok(vec![
                OsString::from(
                    "--proxy-server=http=http://127.0.0.1:8080;https=https://127.0.0.1:8443"
                ),
                OsString::from(
                    "--proxy-bypass-list=example.com,*.example.com,.internal.test,*.skip.test,127.0.0.1,example.com:8080,http://url.test,[::1]"
                ),
            ])
        );
        assert_eq!(blood_proxy_arguments(None, None, None), Ok(vec![]));
    }
}

//  ███████╗ █████╗ ██╗██╗     ██╗███╗   ██╗ ██████╗
//  ██╔════╝██╔══██╗██║██║     ██║████╗  ██║██╔════╝
//  █████╗  ███████║██║██║     ██║██╔██╗ ██║██║  ███╗
//  ██╔══╝  ██╔══██║██║██║     ██║██║╚██╗██║██║   ██║
//  ██║     ██║  ██║███████╗███████║██║ ╚████║╚██████╔╝
//  ╚═╝     ╚═╝  ╚═╝╚══════╝╚══════╝╚═╝  ╚═══╝ ╚═════╝

#[cfg(test)]
mod failing {
    use monolith::browser::{blood_proxy_arguments, is_blood};
    use std::path::Path;

    #[test]
    fn rejects_other_executables() {
        assert!(!is_blood(Path::new("/usr/bin/firefox")));
        assert!(!is_blood(Path::new("/usr/bin/chromium")));
        assert!(!is_blood(Path::new("/usr/bin/moli")));
        assert!(!is_blood(Path::new("/opt/blood-browser/firefox")));
    }

    #[test]
    fn refuses_proxy_credentials() {
        let password = blood_proxy_arguments(Some("http://user:secret@127.0.0.1:8080"), None, None)
            .unwrap_err();
        assert!(password.contains("username or password"), "{password}");
        assert!(blood_proxy_arguments(None, Some("http://user@127.0.0.1:8443"), None).is_err());
    }
}
