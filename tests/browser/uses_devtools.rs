//  ██████╗  █████╗ ███████╗███████╗██╗███╗   ██╗ ██████╗
//  ██╔══██╗██╔══██╗██╔════╝██╔════╝██║████╗  ██║██╔════╝
//  ██████╔╝███████║███████╗███████╗██║██╔██╗ ██║██║  ███╗
//  ██╔═══╝ ██╔══██║╚════██║╚════██║██║██║╚██╗██║██║   ██║
//  ██║     ██║  ██║███████║███████║██║██║ ╚████║╚██████╔╝
//  ╚═╝     ╚═╝  ╚═╝╚══════╝╚══════╝╚═╝╚═╝  ╚═══╝ ╚═════╝

#[cfg(test)]
mod passing {
    use monolith::browser::uses_devtools;
    use std::path::Path;

    #[test]
    fn chromium_and_browsers_based_on_it() {
        assert!(uses_devtools(Path::new("/snap/bin/chromium")));
        assert!(uses_devtools(Path::new("/usr/bin/google-chrome")));
        assert!(uses_devtools(Path::new("/usr/bin/brave-browser")));
        assert!(uses_devtools(Path::new("/usr/bin/microsoft-edge")));
    }

    #[test]
    fn executable_names_with_uppercase_letters() {
        assert!(uses_devtools(Path::new(
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
        )));
    }

    #[test]
    fn moli() {
        assert!(uses_devtools(Path::new("/usr/bin/moli")));
        assert!(uses_devtools(Path::new("/usr/local/bin/Moli")));
        assert!(uses_devtools(Path::new("moli.exe")));
    }

    #[test]
    fn blood() {
        assert!(uses_devtools(Path::new(
            "/home/user/.local/bin/blood-browser"
        )));
        assert!(uses_devtools(Path::new("/usr/local/bin/Blood-Browser")));
        assert!(uses_devtools(Path::new("blood-browser.exe")));
        assert!(uses_devtools(Path::new("/tmp/blood-browser-linux-x64")));
    }
}

//  ███████╗ █████╗ ██╗██╗     ██╗███╗   ██╗ ██████╗
//  ██╔════╝██╔══██╗██║██║     ██║████╗  ██║██╔════╝
//  █████╗  ███████║██║██║     ██║██╔██╗ ██║██║  ███╗
//  ██╔══╝  ██╔══██║██║██║     ██║██║╚██╗██║██║   ██║
//  ██║     ██║  ██║██║███████╗██║██║ ╚████║╚██████╔╝
//  ╚═╝     ╚═╝  ╚═╝╚═╝╚══════╝╚═╝╚═╝  ╚═══╝ ╚═════╝

#[cfg(test)]
mod failing {
    use monolith::browser::uses_devtools;
    use std::path::Path;

    #[test]
    fn firefox_and_browsers_based_on_it() {
        assert!(!uses_devtools(Path::new("/usr/bin/firefox")));
        assert!(!uses_devtools(Path::new("/usr/bin/librewolf")));
        assert!(!uses_devtools(Path::new("/usr/bin/icecat")));
    }

    #[test]
    fn directories_do_not_matter() {
        assert!(!uses_devtools(Path::new("/opt/chrome/firefox")));
        assert!(!uses_devtools(Path::new("/opt/moli/firefox")));
        assert!(!uses_devtools(Path::new("/opt/blood-browser/firefox")));
    }
}
