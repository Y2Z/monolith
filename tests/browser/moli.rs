//  ██████╗  █████╗ ███████╗███████╗██╗███╗   ██╗ ██████╗
//  ██╔══██╗██╔══██╗██╔════╝██╔════╝██║████╗  ██║██╔════╝
//  ██████╔╝███████║███████╗███████╗██║██╔██╗ ██║██║  ███╗
//  ██╔═══╝ ██╔══██║╚════██║╚════██║██║██║╚██╗██║██║   ██║
//  ██║     ██║  ██║███████║███████║██║██║ ╚████║╚██████╔╝
//  ╚═╝     ╚═╝  ╚═╝╚══════╝╚══════╝╚═╝╚═╝  ╚═══╝ ╚═════╝

#[cfg(test)]
mod passing {
    use monolith::browser::{
        is_moli, moli_arguments, moli_debugger_endpoint, parse_moli_address,
        parse_moli_debugger_url,
    };
    use monolith::core::MonolithOptions;
    use std::ffi::OsString;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::path::Path;
    use std::thread;

    fn serve_once(
        build_response: impl FnOnce(&str) -> String,
    ) -> (String, thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let response = build_response(&address);
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut chunk = [0u8; 256];
            while !request.windows(4).any(|window| window == b"\r\n\r\n") {
                match stream.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(count) => request.extend_from_slice(&chunk[..count]),
                }
            }
            let _ = stream.write_all(response.as_bytes());
            String::from_utf8_lossy(&request).into_owned()
        });
        (address, handle)
    }

    #[test]
    fn detects_moli_executable() {
        assert!(is_moli(Path::new("/usr/bin/moli")));
        assert!(is_moli(Path::new("/usr/local/bin/Moli")));
        assert!(is_moli(Path::new("moli.exe")));
    }

    #[test]
    fn builds_default_arguments() {
        let arguments = moli_arguments(&MonolithOptions::default()).unwrap();

        assert_eq!(
            arguments,
            vec![
                OsString::from("serve"),
                OsString::from("--host"),
                OsString::from("127.0.0.1"),
                OsString::from("--port"),
                OsString::from("0"),
                OsString::from("--log-level"),
                OsString::from("info"),
                OsString::from("--realtime"),
                OsString::from("--resource"),
            ]
        );
    }

    #[test]
    fn passes_custom_user_agent() {
        let options = MonolithOptions {
            browser_user_agent: Some("Agent".to_string()),
            ..Default::default()
        };
        let arguments = moli_arguments(&options).unwrap();

        assert!(
            arguments
                .windows(2)
                .any(|pair| pair == [OsString::from("--user-agent"), OsString::from("Agent")])
        );
    }

    #[test]
    fn parses_moli_address_from_stderr() {
        assert_eq!(
            parse_moli_address(
                "2026-12-04T06:00:00Z INFO protocol server listening addr=127.0.0.1:41187\n"
            ),
            Some("127.0.0.1:41187".to_string())
        );
        assert_eq!(
            parse_moli_address("protocol server listening addr=127.0.0.1:9222 protocol=cdp"),
            Some("127.0.0.1:9222".to_string())
        );
    }

    #[test]
    fn parses_debugger_url_from_version_json() {
        let body = br#"{"webSocketDebuggerUrl":"ws://127.0.0.1:9222/devtools/browser/abc-123"}"#;

        assert_eq!(
            parse_moli_debugger_url("127.0.0.1:9222", body).unwrap(),
            "127.0.0.1:9222/devtools/browser/abc-123"
        );
    }

    #[test]
    fn discovers_debugger_endpoint_over_http() {
        let (address, server) = serve_once(|address| {
            let body = format!(
                r#"{{"webSocketDebuggerUrl":"ws://{}/devtools/browser/abc-123"}}"#,
                address
            );
            format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                body.len(),
                body
            )
        });

        let endpoint = moli_debugger_endpoint(&address).unwrap();
        let request = server.join().unwrap();

        assert_eq!(endpoint, format!("{}/devtools/browser/abc-123", address));
        assert!(request.starts_with("GET /json/version HTTP/1.1\r\n"));
    }

    #[test]
    fn discovers_debugger_endpoint_with_chunked_encoding() {
        let (address, server) = serve_once(|address| {
            let body = format!(
                r#"{{"webSocketDebuggerUrl":"ws://{}/devtools/browser/chunked-1"}}"#,
                address
            );
            let (first, second) = body.split_at(body.len() / 2);
            format!(
                concat!(
                    "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n",
                    "{:x};ext=1\r\n{}\r\n{:x}\r\n{}\r\n0\r\n\r\n"
                ),
                first.len(),
                first,
                second.len(),
                second
            )
        });

        let endpoint = moli_debugger_endpoint(&address).unwrap();
        let _ = server.join().unwrap();

        assert_eq!(endpoint, format!("{}/devtools/browser/chunked-1", address));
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
    use monolith::browser::{
        is_moli, moli_arguments, moli_debugger_endpoint, parse_moli_address,
        parse_moli_debugger_url,
    };
    use monolith::core::MonolithOptions;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::path::Path;
    use std::thread;

    #[test]
    fn rejects_non_moli_executables() {
        assert!(!is_moli(Path::new("/usr/bin/firefox")));
        assert!(!is_moli(Path::new("/usr/bin/chromium")));
        assert!(!is_moli(Path::new("/opt/moli/firefox")));
        assert!(!is_moli(Path::new("/usr/bin/moli-helper")));
    }

    #[test]
    fn rejects_insecure_option() {
        let options = MonolithOptions {
            insecure: true,
            ..Default::default()
        };

        assert!(moli_arguments(&options).is_err());
    }

    #[test]
    fn rejects_non_loopback_or_invalid_addresses() {
        assert_eq!(
            parse_moli_address("protocol server listening addr=0.0.0.0:9222"),
            None
        );
        assert_eq!(
            parse_moli_address("protocol server listening addr=192.168.1.10:9222"),
            None
        );
        assert_eq!(
            parse_moli_address("protocol server listening addr=127.0.0.1:0"),
            None
        );
        assert_eq!(parse_moli_address("starting moli"), None);
    }

    #[test]
    fn rejects_invalid_debugger_urls() {
        assert!(
            parse_moli_debugger_url(
                "127.0.0.1:9222",
                br#"{"webSocketDebuggerUrl":"ws://127.0.0.1:9999/devtools/browser/abc"}"#,
            )
            .is_err()
        );
        assert!(
            parse_moli_debugger_url(
                "127.0.0.1:9222",
                br#"{"webSocketDebuggerUrl":"ws://127.0.0.1:9222/devtools/browser/"}"#,
            )
            .is_err()
        );
        assert!(
            parse_moli_debugger_url(
                "127.0.0.1:9222",
                br#"{"webSocketDebuggerUrl":"ws://127.0.0.1:9222/devtools/browser/a/b"}"#,
            )
            .is_err()
        );
        assert!(
            parse_moli_debugger_url(
                "127.0.0.1:9222",
                br#"{"webSocketDebuggerUrl":"ws://127.0.0.1:9222/devtools/browser/abc?x=1"}"#,
            )
            .is_err()
        );
        assert!(parse_moli_debugger_url("127.0.0.1:9222", b"not json").is_err());
        assert!(parse_moli_debugger_url("127.0.0.1:9222", b"{}").is_err());
    }

    #[test]
    fn rejects_non_loopback_endpoint_query() {
        assert!(moli_debugger_endpoint("192.168.1.10:9222").is_err());
        assert!(moli_debugger_endpoint("127.0.0.1:0").is_err());
    }

    #[test]
    fn rejects_non_200_http_response() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buffer = [0u8; 256];
            let _ = stream.read(&mut buffer);
            let _ = stream
                .write_all(b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\n\r\n");
        });

        assert!(moli_debugger_endpoint(&address).is_err());
        handle.join().unwrap();
    }
}
