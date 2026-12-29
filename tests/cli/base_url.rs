//  ██████╗  █████╗ ███████╗███████╗██╗███╗   ██╗ ██████╗
//  ██╔══██╗██╔══██╗██╔════╝██╔════╝██║████╗  ██║██╔════╝
//  ██████╔╝███████║███████╗███████╗██║██╔██╗ ██║██║  ███╗
//  ██╔═══╝ ██╔══██║╚════██║╚════██║██║██║╚██╗██║██║   ██║
//  ██║     ██║  ██║███████║███████║██║██║ ╚████║╚██████╔╝
//  ╚═╝     ╚═╝  ╚═╝╚══════╝╚══════╝╚═╝╚═╝  ╚═══╝ ╚═════╝

#[cfg(test)]
mod passing {
    use assert_cmd::prelude::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::thread;

    /// Site that has given page at /dir/page.html, and stylesheets that say where they're from
    /// everywhere else. Returns its origin.
    fn serve(page: &'static str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());

        thread::spawn(move || {
            for mut stream in listener.incoming().map_while(Result::ok) {
                let head: Vec<String> = BufReader::new(&stream)
                    .lines()
                    .map_while(Result::ok)
                    .take_while(|line| !line.is_empty())
                    .collect();
                let path = head
                    .first()
                    .and_then(|line| line.split(' ').nth(1))
                    .unwrap_or("");
                let (media_type, body) = match path {
                    "/dir/page.html" => ("text/html", page.to_string()),
                    _ => ("text/css", format!("p{{--from:{path}}}")),
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\n\
                     Content-Type: {media_type}\r\n\
                     Content-Length: {}\r\n\
                     Connection: close\r\n\r\n\
                     {body}",
                    body.len(),
                );
            }
        });

        origin
    }

    #[test]
    fn add_new_when_provided() {
        let mut cmd = crate::cli::monolith();
        let out = cmd
            .arg("-b")
            .arg("http://localhost:30701/")
            .arg("data:text/html,Hello%2C%20World!")
            .output()
            .unwrap();

        // STDERR should be empty
        assert_eq!(String::from_utf8_lossy(&out.stderr), "");

        // STDOUT should contain newly added base URL
        assert_eq!(
            crate::cli::without_metadata(&out.stdout),
            r#"<html><head><base href="http://localhost:30701/"><meta name="robots" content="none"></head><body>Hello, World!</body></html>
"#
        );

        // Exit code should be 0
        out.assert().code(0);
    }

    #[test]
    fn keep_existing_when_none_provided() {
        let mut cmd = crate::cli::monolith();
        let out = cmd
            .arg("data:text/html,<base href=\"http://localhost:30701/\" />Hello%2C%20World!")
            .output()
            .unwrap();

        // STDERR should be empty
        assert_eq!(String::from_utf8_lossy(&out.stderr), "");

        // STDOUT should contain newly added base URL
        assert_eq!(
            crate::cli::without_metadata(&out.stdout),
            r#"<html><head><base href="http://localhost:30701/"><meta name="robots" content="none"></head><body>Hello, World!</body></html>
"#
        );

        // Exit code should be 0
        out.assert().code(0);
    }

    #[test]
    fn use_first_that_has_href() {
        let mut cmd = crate::cli::monolith();
        let out = cmd
            .arg("data:text/html,<base target=\"_blank\" /><base href=\"http://localhost:30701/dir/\" /><a href=\"page.html\">Link</a>")
            .output()
            .unwrap();

        // STDERR should be empty
        assert_eq!(String::from_utf8_lossy(&out.stderr), "");

        // STDOUT should contain the link resolved against the second BASE element
        assert_eq!(
            crate::cli::without_metadata(&out.stdout),
            r#"<html><head><base target="_blank"><base href="http://localhost:30701/dir/"><meta name="robots" content="none"></head><body><a href="http://localhost:30701/dir/page.html">Link</a></body></html>
"#
        );

        // Exit code should be 0
        out.assert().code(0);
    }

    #[test]
    fn relative_gets_resolved_once() {
        for page in [
            "<base href=\"assets/\"><link rel=\"stylesheet\" href=\"style.css\"><a href=\"next.html\">Next</a>",
            "<base target=\"_blank\"><base href=\"assets/\"><link rel=\"stylesheet\" href=\"style.css\"><a href=\"next.html\">Next</a>",
        ] {
            let origin = serve(page);
            let mut cmd = crate::cli::monolith();
            let out = cmd.arg(format!("{origin}/dir/page.html")).output().unwrap();
            let html = crate::cli::without_metadata(&out.stdout);

            // STDOUT should contain everything resolved against the same base URL
            assert!(
                html.contains(&format!("<base href=\"{origin}/dir/assets/\">")),
                "{html}"
            );
            assert!(html.contains("p{--from:/dir/assets/style.css}"), "{html}");
            assert!(
                html.contains(&format!("<a href=\"{origin}/dir/assets/next.html\">")),
                "{html}"
            );

            // Exit code should be 0
            out.assert().code(0);
        }
    }

    #[test]
    fn relative_gets_resolved_once_within_srcdoc() {
        for page in [
            "<base href=\"assets/\"><iframe srcdoc=\"<base href='frame/'><link rel=stylesheet href=style.css><a href=next.html>Next</a>\"></iframe>",
            "<base href=\"assets/\"><iframe srcdoc=\"<base target=_blank><base href='frame/'><link rel=stylesheet href=style.css><a href=next.html>Next</a>\"></iframe>",
        ] {
            let origin = serve(page);
            let mut cmd = crate::cli::monolith();
            let out = cmd.arg(format!("{origin}/dir/page.html")).output().unwrap();
            let html = crate::cli::without_metadata(&out.stdout)
                .replace("&lt;", "<")
                .replace("&gt;", ">")
                .replace("&quot;", "\"");

            // STDOUT should contain the frame's base URL resolved against the one of the page
            assert!(
                html.contains(&format!("<base href=\"{origin}/dir/assets/frame/\">")),
                "{html}"
            );
            assert!(
                html.contains("p{--from:/dir/assets/frame/style.css}"),
                "{html}"
            );
            assert!(
                html.contains(&format!("<a href=\"{origin}/dir/assets/frame/next.html\">")),
                "{html}"
            );

            // Exit code should be 0
            out.assert().code(0);
        }
    }

    #[test]
    fn override_existing_when_provided() {
        let mut cmd = crate::cli::monolith();
        let out = cmd
            .arg("-b")
            .arg("http://localhost/")
            .arg("data:text/html,<base href=\"http://localhost:30701/\" />Hello%2C%20World!")
            .output()
            .unwrap();

        // STDERR should be empty
        assert_eq!(String::from_utf8_lossy(&out.stderr), "");

        // STDOUT should contain newly added base URL
        assert_eq!(
            crate::cli::without_metadata(&out.stdout),
            r#"<html><head><base href="http://localhost/"><meta name="robots" content="none"></head><body>Hello, World!</body></html>
"#
        );

        // Exit code should be 0
        out.assert().code(0);
    }

    #[test]
    fn set_existing_to_empty_when_empty_provided() {
        let mut cmd = crate::cli::monolith();
        let out = cmd
            .arg("-b")
            .arg("")
            .arg("data:text/html,<base href=\"http://localhost:30701/\" />Hello%2C%20World!")
            .output()
            .unwrap();

        // STDERR should be empty
        assert_eq!(String::from_utf8_lossy(&out.stderr), "");

        // STDOUT should contain newly added base URL
        assert_eq!(
            crate::cli::without_metadata(&out.stdout),
            r#"<html><head><base href=""><meta name="robots" content="none"></head><body>Hello, World!</body></html>
"#
        );

        // Exit code should be 0
        out.assert().code(0);
    }
}
