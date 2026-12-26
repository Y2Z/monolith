//  ██████╗  █████╗ ███████╗███████╗██╗███╗   ██╗ ██████╗
//  ██╔══██╗██╔══██╗██╔════╝██╔════╝██║████╗  ██║██╔════╝
//  ██████╔╝███████║███████╗███████╗██║██╔██╗ ██║██║  ███╗
//  ██╔═══╝ ██╔══██║╚════██║╚════██║██║██║╚██╗██║██║   ██║
//  ██║     ██║  ██║███████║███████║██║██║ ╚████║╚██████╔╝
//  ╚═╝     ╚═╝  ╚═╝╚══════╝╚══════╝╚═╝╚═╝  ╚═══╝ ╚═════╝

#[cfg(test)]
mod passing {
    use monolith::cookies;

    #[test]
    fn parse_file() {
        let file_contents = r#"# Netscape HTTP Cookie File
127.0.0.1	FALSE	/	FALSE	0	USER_TOKEN	in"#;
        let result = cookies::parse_cookie_file_contents(file_contents).unwrap();
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].domain, "127.0.0.1");
        assert!(!result[0].include_subdomains);
        assert_eq!(result[0].path, "/");
        assert!(!result[0].https_only);
        assert_eq!(result[0].expires, 0);
        assert_eq!(result[0].name, "USER_TOKEN");
        assert_eq!(result[0].value, "in");
    }

    #[test]
    fn parse_file_with_byte_order_mark() {
        let file_contents =
            "\u{feff}# Netscape HTTP Cookie File\n127.0.0.1\tFALSE\t/\tFALSE\t0\tUSER_TOKEN\tin\n";
        let result = cookies::parse_cookie_file_contents(file_contents).unwrap();
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].name, "USER_TOKEN");
    }

    #[test]
    fn parse_multiline_file() {
        let file_contents = r#"# HTTP Cookie File
127.0.0.1	FALSE	/	FALSE	0	USER_TOKEN	in
127.0.0.1	TRUE	/	TRUE	9	USER_TOKEN	out

"#;
        let result = cookies::parse_cookie_file_contents(file_contents).unwrap();
        assert_eq!(result.len(), 2);
        assert_eq!(result[0].domain, "127.0.0.1");
        assert!(!result[0].include_subdomains);
        assert_eq!(result[0].path, "/");
        assert!(!result[0].https_only);
        assert_eq!(result[0].expires, 0);
        assert_eq!(result[0].name, "USER_TOKEN");
        assert_eq!(result[0].value, "in");
        assert_eq!(result[1].domain, "127.0.0.1");
        assert!(result[1].include_subdomains);
        assert_eq!(result[1].path, "/");
        assert!(result[1].https_only);
        assert_eq!(result[1].expires, 9);
        assert_eq!(result[1].name, "USER_TOKEN");
        assert_eq!(result[1].value, "out");
    }

    #[test]
    fn http_only_cookies() {
        let file_contents = "# Netscape HTTP Cookie File\n\
            # A comment\n\
            #HttpOnly_.example.com\tTRUE\t/\tTRUE\t0\tSESSION\tabc\n";
        let result = cookies::parse_cookie_file_contents(file_contents).unwrap();
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].domain, ".example.com");
        assert!(result[0].include_subdomains);
        assert!(result[0].https_only);
        assert_eq!(result[0].name, "SESSION");
        assert_eq!(result[0].value, "abc");
    }

    #[test]
    fn unusual_expiration_times() {
        for (expires, expected) in [
            ("", Some(0)),
            ("-1", Some(0)),
            ("1893456000.123456", Some(1893456000)),
            ("1893456000.abc", None),
            ("1893456000.", None),
            ("1893456000.1.2", None),
            ("never", None),
        ] {
            let file_contents = format!(
                "# Netscape HTTP Cookie File\nexample.com\tFALSE\t/\tFALSE\t{expires}\tA\tb\n"
            );
            let result = cookies::parse_cookie_file_contents(&file_contents).unwrap();
            assert_eq!(result.first().map(|cookie| cookie.expires), expected);
        }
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
    use monolith::cookies;

    #[test]
    fn empty() {
        let file_contents = "";
        let result = cookies::parse_cookie_file_contents(file_contents).unwrap();
        assert_eq!(result.len(), 0);
    }

    #[test]
    fn no_header() {
        let file_contents = "127.0.0.1	FALSE	/	FALSE	0	USER_TOKEN	in";
        assert!(cookies::parse_cookie_file_contents(file_contents).is_err());
    }

    #[test]
    fn spaces_instead_of_tabs() {
        let file_contents =
            "# HTTP Cookie File\n127.0.0.1   FALSE   /   FALSE   0   USER_TOKEN  in";
        let result = cookies::parse_cookie_file_contents(file_contents).unwrap();
        assert_eq!(result.len(), 0);
    }
}
