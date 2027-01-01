//  ██████╗  █████╗ ███████╗███████╗██╗███╗   ██╗ ██████╗
//  ██╔══██╗██╔══██╗██╔════╝██╔════╝██║████╗  ██║██╔════╝
//  ██████╔╝███████║███████╗███████╗██║██╔██╗ ██║██║  ███╗
//  ██╔═══╝ ██╔══██║╚════██║╚════██║██║██║╚██╗██║██║   ██║
//  ██║     ██║  ██║███████║███████║██║██║ ╚████║╚██████╔╝
//  ╚═╝     ╚═╝  ╚═╝╚══════╝╚══════╝╚═╝╚═╝  ╚═══╝ ╚═════╝

#[cfg(test)]
mod passing {
    use monolith::html;

    #[test]
    fn first_recognized_charset_wins() {
        let html = br#"<meta charset="replacement">
            <meta http-equiv="content-type" content="text/html;charset=Shift_JIS">
            <meta charset="utf-8">"#;
        let dom = html::html_to_dom(html, String::new());
        assert_eq!(
            html::get_charset(&dom.document).as_deref(),
            Some("Shift_JIS")
        );
    }

    #[test]
    fn meta_content_type() {
        let html = "<!doctype html>
<html>
    <head>
        <meta http-equiv=\"content-type\" content=\"text/html;charset=GB2312\" />
    </head>
    <body>
    </body>
</html>";
        let dom = html::html_to_dom(html.as_bytes(), "".to_string());

        assert_eq!(html::get_charset(&dom.document), Some("GB2312".to_string()));
    }

    #[test]
    fn meta_charset() {
        let html = "<!doctype html>
<html>
    <head>
        <meta charset=\"GB2312\" />
    </head>
    <body>
    </body>
</html>";
        let dom = html::html_to_dom(html.as_bytes(), "".to_string());

        assert_eq!(html::get_charset(&dom.document), Some("GB2312".to_string()));
    }

    #[test]
    fn multiple_conflicting_meta_charset_first() {
        let html = "<!doctype html>
<html>
    <head>
        <meta charset=\"utf-8\" />
        <meta http-equiv=\"content-type\" content=\"text/html;charset=GB2312\" />
    </head>
    <body>
    </body>
</html>";
        let dom = html::html_to_dom(html.as_bytes(), "".to_string());

        assert_eq!(html::get_charset(&dom.document), Some("utf-8".to_string()));
    }
    #[test]
    fn multiple_conflicting_meta_content_type_first() {
        let html = "<!doctype html>
<html>
    <head>
        <meta http-equiv=\"content-type\" content=\"text/html;charset=GB2312\" />
        <meta charset=\"utf-8\" />
    </head>
    <body>
    </body>
</html>";
        let dom = html::html_to_dom(html.as_bytes(), "".to_string());

        assert_eq!(html::get_charset(&dom.document), Some("GB2312".to_string()));
    }

    #[test]
    fn meta_content_type_without_charset_then_meta_charset() {
        let html = "<!doctype html>
<html>
    <head>
        <meta http-equiv=\"content-type\" content=\"text/html\" />
        <meta charset=\"GB2312\" />
    </head>
    <body>
    </body>
</html>";
        let dom = html::html_to_dom(html.as_bytes(), "".to_string());

        assert_eq!(html::get_charset(&dom.document), Some("GB2312".to_string()));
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
    use monolith::html;

    #[test]
    fn meta_content_type_without_charset() {
        // Without a charset parameter, this META doesn't declare any encoding
        let html = "<!doctype html>
<html>
    <head>
        <meta http-equiv=\"content-type\" content=\"text/html\" />
    </head>
    <body>
    </body>
</html>";
        let dom = html::html_to_dom(html.as_bytes(), "".to_string());

        assert_eq!(html::get_charset(&dom.document), None);
    }

    #[test]
    fn no_meta() {
        let html = "<!doctype html><html><head><title>x</title></head><body></body></html>";
        let dom = html::html_to_dom(html.as_bytes(), "".to_string());

        assert_eq!(html::get_charset(&dom.document), None);
    }
}
