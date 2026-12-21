//  ██████╗  █████╗ ███████╗███████╗██╗███╗   ██╗ ██████╗
//  ██╔══██╗██╔══██╗██╔════╝██╔════╝██║████╗  ██║██╔════╝
//  ██████╔╝███████║███████╗███████╗██║██╔██╗ ██║██║  ███╗
//  ██╔═══╝ ██╔══██║╚════██║╚════██║██║██║╚██╗██║██║   ██║
//  ██║     ██║  ██║███████║███████║██║██║ ╚████║╚██████╔╝
//  ╚═╝     ╚═╝  ╚═╝╚══════╝╚══════╝╚═╝╚═╝  ╚═══╝ ╚═════╝

#[cfg(test)]
mod passing {
    use monolith::core::MonolithOptions;
    use monolith::html;
    use monolith::simple::simplify_document;

    fn simplify(html: &str, add_styles: bool) -> String {
        let dom = html::html_to_dom(html.as_bytes(), "".to_string());
        simplify_document(&dom, add_styles);

        String::from_utf8_lossy(&html::serialize_document(
            dom,
            "".to_string(),
            &MonolithOptions::default(),
        ))
        .to_string()
    }

    const PARAGRAPH: &str = "This paragraph is long enough to count as a part of the article, \
        and it has got a few commas in it, which is what actual prose tends to look like, \
        unlike the things you would find in menus and footers of a website.";

    fn page() -> String {
        format!(
            "<html><head><title>Story | Site</title><script src=\"a.js\"></script>\
            <link rel=\"stylesheet\" href=\"a.css\"></head><body>\
            <div class=\"site-header\"><a href=\"/\">Home</a></div>\
            <nav><a href=\"/a\">Link</a></nav>\
            <div id=\"content\"><h1>Story</h1><p class=\"lead\" style=\"color: red\">{0}</p>\
            <p>{0}</p><img src=\"a.png\"><p>{0}</p></div>\
            <div class=\"sidebar\"><p>{0}</p></div>\
            <footer><p>{0}</p></footer>\
            </body></html>",
            PARAGRAPH
        )
    }

    #[test]
    fn keeps_the_article() {
        let result = simplify(&page(), false);

        assert_eq!(result.matches("This paragraph").count(), 3);
        assert!(result.contains("<h1>Story</h1>"));
        assert!(result.contains("<img src=\"a.png\">"));
    }

    #[test]
    fn drops_everything_around_the_article() {
        let result = simplify(&page(), false);

        assert!(!result.contains("Home"));
        assert!(!result.contains("<nav"));
        assert!(!result.contains("<footer"));
        assert!(!result.contains("sidebar"));
        assert!(!result.contains("<script"));
        assert!(!result.contains("a.css"));
    }

    #[test]
    fn drops_attributes_that_affect_looks() {
        let result = simplify(&page(), false);

        assert!(!result.contains("class="));
        assert!(!result.contains("style="));
    }

    #[test]
    fn adds_styles_only_when_asked_to() {
        assert!(simplify(&page(), true).contains("color-scheme: light dark"));
        assert!(!simplify(&page(), false).contains("<style"));
    }

    #[test]
    fn keeps_title_and_favicon() {
        let result = simplify(
            "<html><head><title>a</title><link rel=\"icon\" href=\"a.ico\"></head><body></body></html>",
            false,
        );

        assert!(result.contains("<title>a</title>"));
        assert!(result.contains("a.ico"));
    }

    #[test]
    fn adds_heading_if_article_has_none() {
        let result = simplify(
            &format!(
                "<html><head><title>Story</title></head><body><article><p>{0}</p><p>{0}</p></article></body></html>",
                PARAGRAPH
            ),
            false,
        );

        assert!(result.contains("<h1>Story</h1><hr>"));
    }

    #[test]
    fn keeps_contents_of_deeply_nested_articles() {
        let result = simplify(
            &format!(
                "<html><head></head><body class=\"a\"><div><main><div><div><article>\
                <p>{0}</p><p>{0}</p></article></div></div></main></div></body></html>",
                PARAGRAPH
            ),
            false,
        );

        assert_eq!(result.matches("This paragraph").count(), 2);
        assert!(!result.contains("class="));
    }

    #[test]
    fn utility_classes_do_not_count() {
        let result = simplify(
            &format!(
                "<html><head></head><body><div class=\"[--sticky-top:var(--header-h)] md:nav-x\">\
                <div><p>{0}</p><p>{0}</p></div></div></body></html>",
                PARAGRAPH
            ),
            false,
        );

        assert_eq!(result.matches("This paragraph").count(), 2);
    }

    #[test]
    fn only_whole_words_count() {
        let result = simplify(
            &format!(
                "<html><head></head><body><div class=\"threads\"><p>{0}</p><p>{0}</p></div></body></html>",
                PARAGRAPH
            ),
            false,
        );

        assert_eq!(result.matches("This paragraph").count(), 2);
    }

    #[test]
    fn plurals_count() {
        let result = simplify(
            &format!(
                "<html><head></head><body><article><p>{0}</p><p>{0}</p></article>\
                <div class=\"post-comments\"><p>Comment</p></div>\
                <div class=\"comments\"><p>Comment</p></div></body></html>",
                PARAGRAPH
            ),
            false,
        );

        assert!(!result.contains("Comment"));
    }

    #[test]
    fn drops_attributes_of_root_element_and_comments() {
        let result = simplify(
            "<html lang=\"en\" style=\"a\"><head></head><body><!-- a --><p>b</p></body></html>",
            false,
        );

        assert!(result.contains("<html lang=\"en\">"));
        assert!(!result.contains("<!--"));
    }

    #[test]
    fn reports_pages_with_barely_any_text() {
        let dom = html::html_to_dom(
            "<html><head></head><body><div id=\"root\"></div></body></html>".as_bytes(),
            "".to_string(),
        );

        assert!(!simplify_document(&dom, false));
    }

    #[test]
    fn single_article_element_is_all_that_matters() {
        let result = simplify(
            &format!(
                "<html><head></head><body><div><span>Site</span><main><span>Site</span>\
                <article><p>{0}</p><p>{0}</p></article></main></div></body></html>",
                PARAGRAPH
            ),
            false,
        );

        assert_eq!(result.matches("This paragraph").count(), 2);
        assert!(!result.contains("Site"));
    }

    #[test]
    fn drops_citations_and_links_to_other_articles() {
        let result = simplify(
            &format!(
                "<html><head></head><body><article><p>{0}</p><p>{0}</p>\
                <section id=\"citations\"><h2>Author</h2><div>Someone</div></section>\
                <div><h2>Keep</h2><div><img src=\"a.png\"><a href=\"b\">Some other article on the same website</a></div></div>\
                </article></body></html>",
                PARAGRAPH
            ),
            false,
        );

        assert!(!result.contains("Someone"));
        assert!(!result.contains("a.png"));
    }

    #[test]
    fn drops_lifeless_widgets() {
        let result = simplify(
            &format!(
                "<html><head></head><body><article><div><span>Loading\u{2026}</span></div>\
                <audio></audio><p>{0}</p><p>{0}</p></article></body></html>",
                PARAGRAPH
            ),
            false,
        );

        assert!(!result.contains("Loading"));
        assert!(!result.contains("<audio"));
    }

    #[test]
    fn places_streamed_contents() {
        let result = simplify(
            &format!(
                "<html><head></head><body><article><p>{0}</p><div><template id=\"B:0\"></template></div>\
                <p>{0}</p></article><div hidden=\"\" id=\"S:0\"><p>Streamed</p></div></body></html>",
                PARAGRAPH
            ),
            false,
        );

        let streamed = result.find("Streamed").unwrap();
        assert!(result.find("This paragraph").unwrap() < streamed);
        assert!(streamed < result.rfind("This paragraph").unwrap());
        assert!(!result.contains("<template"));
    }

    #[test]
    fn drops_headings_with_nothing_but_links() {
        let result = simplify(
            &format!(
                "<html><head></head><body><article><p>{0}</p><p>{0}</p>\
                <div><div><h2>Keep reading</h2></div><a href=\"a\">View all</a></div>\
                <div><h2>Next part</h2></div></article></body></html>",
                PARAGRAPH
            ),
            false,
        );

        assert!(!result.contains("Keep reading"));
        assert!(result.contains("Next part"));
    }

    #[test]
    fn keeps_subtitle_and_byline_from_outside_of_the_article() {
        let result = simplify(
            &format!(
                "<html><head></head><body><h1>Title</h1>\
                <h2 class=\"widget__subheadline-text\">Short summary</h2>\
                <div class=\"social-author\"><a class=\"social-author__name\">Some One</a></div>\
                <div class=\"story\"><p>{0}</p><p>{0}</p></div></body></html>",
                PARAGRAPH
            ),
            false,
        );

        assert!(result.contains("<h1>Title</h1><p>Short summary</p><p>By Some One</p><hr>"));
    }

    #[test]
    fn does_not_repeat_what_the_article_already_has() {
        let result = simplify(
            &format!(
                "<html><head></head><body><article><h1>Title</h1>\
                <p class=\"byline\">By Some One</p><p>{0}</p><p>{0}</p></article></body></html>",
                PARAGRAPH
            ),
            false,
        );

        assert_eq!(result.matches("Some One").count(), 1);
    }

    #[test]
    fn drops_labels_of_removed_link_blocks() {
        let result = simplify(
            &format!(
                "<html><head></head><body><article><p>{0}</p><p>{0}</p>\
                <div><div>From Your Site Articles</div><div>Related Articles Around the Web</div></div>\
                </article></body></html>",
                PARAGRAPH
            ),
            false,
        );

        assert!(!result.contains("Related Articles"));
    }

    #[test]
    fn subtitles_have_to_follow_the_title() {
        let result = simplify(
            &format!(
                "<html><head></head><body><span class=\"Subtitle__a\">Menu item</span>\
                <article><p>{0}</p><p>{0}</p></article></body></html>",
                PARAGRAPH
            ),
            false,
        );

        assert!(!result.contains("Menu item"));
    }

    #[test]
    fn takes_name_of_the_website_out_of_the_title() {
        let result = simplify(
            &format!(
                "<html><head><title>Site - A title \u{b7} Site</title>\
                <meta property=\"og:site_name\" content=\"Site\"></head>\
                <body><article><p>{0}</p><p>{0}</p></article></body></html>",
                PARAGRAPH
            ),
            false,
        );

        assert!(result.contains("<h1>A title</h1>"));
    }

    #[test]
    fn keeps_headings_made_up_of_links() {
        let result = simplify(
            &format!(
                "<html><head></head><body><article><p>{0}</p><p>{0}</p>\
                <div><h4>Using <a href=\"a\">FreeBSD packages</a></h4><a href=\"#b\"></a></div>\
                <pre>pkg install monolith</pre></article></body></html>",
                PARAGRAPH
            ),
            false,
        );

        assert!(result.contains("FreeBSD packages"));
    }

    #[test]
    fn measures_code_only_if_there_are_styles() {
        let page = format!(
            "<html><head></head><body><article><p>{0}</p><p>{0}</p>\
            <pre>{1}\nshort</pre><pre>short</pre></article></body></html>",
            PARAGRAPH,
            "a".repeat(100)
        );

        assert!(simplify(&page, true).contains("<pre style=\"--columns: 100\">"));
        assert_eq!(simplify(&page, true).matches("<pre style=").count(), 1);
        assert!(!simplify(&page, false).contains("--columns"));
    }

    #[test]
    fn pages_without_articles_keep_their_contents() {
        let result = simplify(
            "<html><head></head><body><nav>a</nav><p>Short page</p></body></html>",
            false,
        );

        assert!(result.contains("Short page"));
        assert!(!result.contains("<nav"));
    }

    #[test]
    fn framesets_get_left_alone() {
        let result = simplify(
            "<html><head></head><frameset><frame src=\"a.html\"></frameset></html>",
            false,
        );

        assert!(result.contains("<frame"));
    }

    #[test]
    fn keeps_table_wrapper_around_table_based_listings() {
        let mut rows = String::new();
        for i in 1..=10 {
            rows.push_str(&format!(
                "<tr class=\"athing\" id=\"{i}\">\
                 <td class=\"title\"><span class=\"rank\">{i}.</span></td>\
                 <td class=\"votelinks\"><center><a id=\"up_{i}\" href=\"https://news.example/vote?id={i}\"><div class=\"votearrow\"></div></a></center></td>\
                 <td class=\"title\"><a href=\"https://example.com/{i}\">Story number {i} with a descriptive title</a> (<a href=\"https://news.example/from?site=example.com\">example.com</a>)</td>\
                 </tr>\
                 <tr><td colspan=\"2\"></td><td class=\"subtext\">100 points by <a href=\"https://news.example/user\">alice</a> | <a href=\"https://news.example/item?id={i}\">20 comments</a></td></tr>\
                 <tr class=\"spacer\"></tr>"
            ));
        }
        let html = format!(
            "<html><head><title>Hacker News</title></head><body>\
             <center><table id=\"hnmain\"><tbody>\
             <tr><td><a href=\"/\">Hacker News</a> | <a href=\"/newest\">new</a> | <a href=\"/login\">login</a></td></tr>\
             <tr id=\"bigbox\"><td><table><tbody>{rows}</tbody></table></td></tr>\
             <tr><td><a href=\"/guidelines\">Guidelines</a> | <a href=\"/faq\">FAQ</a></td></tr>\
             </tbody></table></center></body></html>"
        );

        let result = simplify(&html, true);

        assert!(result.contains("<h1>Hacker News</h1><hr><table><tbody>"));
        assert!(!result.contains("<hr><tbody>"));
        assert!(!result.contains("Guidelines"));
        assert!(!result.contains("login"));
        assert!(!result.contains("<center"));
        assert!(!result.contains("up_1"));
        assert!(result.contains("Story number 1 with a descriptive title"));
        assert!(result.contains("Story number 10 with a descriptive title"));
        assert!(result.contains("20 comments"));
        // Empty upvote TD stays as a cell so the subtext row's colspan="2" stays aligned
        assert!(result.contains("<td></td><td><a href=\"https://example.com/1\">"));
    }

    #[test]
    fn keeps_link_heavy_lists_without_stealing_item_byline() {
        let mut items = String::new();
        for i in 1..=10 {
            items.push_str(&format!(
                "<li id=\"story_{i}\" class=\"story\"><div class=\"story_liner\">\
                 <div class=\"voters\"><a class=\"upvoter\" href=\"/login\">{i}0</a></div>\
                 <div class=\"details\">\
                 <h2 class=\"link\"><a href=\"https://example.com/{i}\">Interesting Link {i}</a></h2>\
                 <ul class=\"tags\"><li><a class=\"tag\" href=\"/t/rust\">rust</a></li></ul>\
                 <a class=\"domain\" href=\"/domains/example.com\">example.com</a>\
                 <div class=\"byline\"><span> via </span><a class=\"u-author\" href=\"/~alice\">alice</a> \
                 <time datetime=\"2026-12-20\">2026-12-20</time>\
                 <span class=\"comments_label\"><span aria-hidden=\"true\"> | </span><a href=\"/s/{i}\">{i} comments</a></span>\
                 </div></div></div>\
                 <a href=\"/s/{i}\" class=\"mobile_comments\"><span>{i}</span></a></li>"
            ));
        }
        let html = format!(
            "<html><head><title>Lobsters</title></head><body>\
             <header id=\"header\"><h1 id=\"logo\"><a href=\"/\">Lobsters</a></h1>\
             <nav><a href=\"/active\">Active</a></nav></header>\
             <main id=\"inside\"><ol class=\"stories list\">{items}</ol></main>\
             <footer><a href=\"/about\">About</a></footer>\
             <span id=\"iab-pcm-sdk\"></span></body></html>"
        );

        let result = simplify(&html, true);

        assert!(result.contains("<h1>Lobsters</h1><hr>"));
        assert!(!result.contains("By via alice"));
        assert!(!result.contains("Active"));
        assert!(!result.contains("About"));
        assert!(!result.contains("iab-pcm-sdk"));
        assert!(!result.contains("upvoter"));
        assert!(!result.contains("/t/rust"));
        assert!(result.contains("Interesting Link 1"));
        assert!(result.contains("Interesting Link 10"));
        assert!(result.contains("10 comments"));
    }

    #[test]
    fn unwraps_single_column_layout_tables() {
        let html = format!(
            "<html><head><title>Essay</title></head><body>\
             <table><tbody><tr><td><p>{0}</p><p>{0}</p></td></tr></tbody></table>\
             </body></html>",
            PARAGRAPH
        );

        let result = simplify(&html, false);

        assert_eq!(result.matches("This paragraph").count(), 2);
        assert!(!result.contains("<table"));
        assert!(!result.contains("<td"));
    }

    #[test]
    fn keeps_reader_styles_despite_strict_site_csp() {
        use monolith::core::create_monolithic_document_from_data;
        use monolith::session::Session;

        let html = format!(
            "<html><head>\
             <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'self'; style-src 'self'\">\
             <title>CSP Page</title></head><body>\
             <article><p>{0}</p><p>{0}</p></article></body></html>",
            PARAGRAPH
        );
        let options = MonolithOptions {
            simplify: true,
            silent: true,
            ..Default::default()
        };
        let mut session = Session::new(None, None, options).unwrap();
        session.go_offline();
        let saved = create_monolithic_document_from_data(
            session,
            html.into_bytes(),
            None,
            Some("https://example.com/post".to_string()),
        )
        .unwrap();
        let result = String::from_utf8(saved.data).unwrap();

        assert!(result.contains("color-scheme: light dark"));
        assert!(!result.contains("<style></style>"));
    }
}
