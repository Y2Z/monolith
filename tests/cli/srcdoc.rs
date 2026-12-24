//  ██████╗  █████╗ ███████╗███████╗██╗███╗   ██╗ ██████╗
//  ██╔══██╗██╔══██╗██╔════╝██╔════╝██║████╗  ██║██╔════╝
//  ██████╔╝███████║███████╗███████╗██║██╔██╗ ██║██║  ███╗
//  ██╔═══╝ ██╔══██║╚════██║╚════██║██║██║╚██╗██║██║   ██║
//  ██║     ██║  ██║███████║███████║██║██║ ╚████║╚██████╔╝
//  ╚═╝     ╚═╝  ╚═╝╚══════╝╚══════╝╚═╝╚═╝  ╚═══╝ ╚═════╝

#[cfg(test)]
mod passing {
    use assert_cmd::prelude::*;
    use std::path::Path;

    #[test]
    fn srcdoc_documents_get_embedded_like_any_other() {
        let mut cmd = crate::cli::monolith();
        let path_html: &Path = Path::new("tests/_data_/srcdoc/index.html");

        let out = cmd.arg("-q").arg(path_html.as_os_str()).output().unwrap();
        let html = crate::cli::without_metadata(&out.stdout);

        // Relative to what they're in, BASE elements of the page included
        assert!(
            html.contains("href=&quot;data:text/css;charset=utf-8,p{color:blue}%0A&quot;"),
            "{html}"
        );
        // Unless they have BASE elements of their own
        assert!(
            html.contains("href=&quot;data:text/css;charset=utf-8,p{color:green}%0A&quot;"),
            "{html}"
        );

        out.assert().code(0);
    }

    #[test]
    fn documents_that_are_not_local_can_not_have_file_base_urls() {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(directory.path().join("secret.txt"), "TOPSECRET").unwrap();
        let base = url::Url::from_directory_path(directory.path()).unwrap();
        let contents =
            "<iframe src=secret.txt></iframe><object data=secret.txt></object><img src=secret.txt>";

        for page in [
            format!("<base href='{base}'>{contents}"),
            format!("<iframe srcdoc=\"<base href='{base}'>{contents}\"></iframe>"),
        ] {
            let mut cmd = crate::cli::monolith();
            let target =
                monolith::url::create_data_url("text/html", "utf-8", page, &base, None).to_string();
            let out = cmd.arg("-q").arg(target).output().unwrap();
            let html = String::from_utf8_lossy(&out.stdout);

            assert!(html.contains("<iframe"), "{html}");
            assert!(!html.contains("TOPSECRET"), "{html}");
        }
    }
}
