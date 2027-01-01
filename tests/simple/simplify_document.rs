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

    #[test]
    fn keeps_inline_svg_attributes_and_strips_unsafe_ones() {
        let html = format!(
            "<html><head></head><body><article><p>{0}</p><p>{0}</p>\
             <svg class=\"diagram\" viewBox=\"0 0 200 100\" width=\"200\" height=\"100\" onclick=\"evil()\">\
             <!-- note --><script>bad()</script>\
             <g class=\"footer\"><path d=\"M0 0L100 100\" fill=\"none\" stroke=\"currentColor\" data-track=\"1\"></path></g>\
             </svg>\
             <svg class=\"social-icon\" viewBox=\"0 0 16 16\"><path d=\"M1 1\"></path></svg>\
             </article></body></html>",
            PARAGRAPH
        );

        let result = simplify(&html, true);

        assert!(result.contains("viewBox=\"0 0 200 100\""));
        assert!(result.contains("width=\"200\""));
        assert!(result.contains("d=\"M0 0L100 100\""));
        assert!(result.contains("stroke=\"currentColor\""));
        assert!(!result.contains("onclick"));
        assert!(!result.contains("data-track"));
        assert!(!result.contains("class="));
        assert!(!result.contains("<script"));
        assert!(!result.contains("<!--"));
        assert!(!result.contains("M1 1"));
        assert!(result.contains("svg[viewBox] { height: auto; }"));
        assert!(result.contains("figure img { display: block; }"));
    }

    #[test]
    fn keeps_playable_media_and_semantic_attributes() {
        let html = format!(
            "<html><head></head><body><article><p>{0}</p><p>{0}</p>\
             <video src=\"clip.mp4\" poster=\"thumb.jpg\" autoplay=\"\" class=\"player\">\
             <track kind=\"subtitles\" src=\"en.vtt\" srclang=\"en\" label=\"English\" default=\"\"></video>\
             <picture><source media=\"(min-width: 800px)\" srcset=\"big.webp\" sizes=\"100vw\" type=\"image/webp\">\
             <img src=\"small.jpg\" sizes=\"50vw\"></picture>\
             <details open=\"\"><summary>More</summary><p>Details</p></details>\
             <ol start=\"5\" reversed=\"\" type=\"a\"><li>Fifth</li></ol>\
             <table><thead><tr><th scope=\"col\">Name</th></tr></thead><tbody><tr><td>Val</td></tr></tbody></table>\
             </article></body></html>",
            PARAGRAPH
        );

        let result = simplify(&html, false);

        assert!(result.contains("controls=\"\""));
        assert!(result.contains("poster=\"thumb.jpg\""));
        assert!(!result.contains("autoplay"));
        assert!(!result.contains("class="));
        assert!(result.contains("kind=\"subtitles\""));
        assert!(result.contains("srclang=\"en\""));
        assert!(result.contains("media=\"(min-width: 800px)\""));
        assert!(result.contains("type=\"image/webp\""));
        assert!(result.contains("sizes=\"50vw\""));
        assert!(result.contains("<details open=\"\">"));
        assert!(result.contains("start=\"5\""));
        assert!(result.contains("reversed=\"\""));
        assert!(result.contains("scope=\"col\""));
    }

    #[test]
    fn promotes_lazy_loaded_media_without_overwriting_real_sources() {
        let large_data_url = format!("data:image/png;base64,{}", "A".repeat(600));
        let html = format!(
            "<html><head></head><body><article><p>{0}</p><p>{0}</p>\
             <img data-src=\"lazy.jpg\" data-srcset=\"lazy.jpg 1x, lazy2.jpg 2x\">\
             <img src=\"data:image/gif;base64,R0lGODlhAQABAAAAACw=\" data-lazy-src=\"real.jpg\">\
             <img src=\"already.jpg\" data-src=\"other.jpg\">\
             <img src=\"{large_data_url}\" data-src=\"remote.png\">\
             <img data-src=\"javascript:alert(1)\">\
             <picture><source data-srcset=\"pic.webp 1x\" type=\"image/webp\"><img data-original=\"pic.jpg\"></picture>\
             </article></body></html>",
            PARAGRAPH
        );

        let result = simplify(&html, false);

        assert!(result.contains("src=\"lazy.jpg\""));
        assert!(result.contains("srcset=\"lazy.jpg 1x, lazy2.jpg 2x\""));
        assert!(result.contains("src=\"real.jpg\""));
        assert!(result.contains("src=\"already.jpg\""));
        assert!(!result.contains("other.jpg"));
        assert!(result.contains(&large_data_url));
        assert!(!result.contains("remote.png"));
        assert!(!result.contains("javascript:"));
        assert!(result.contains("srcset=\"pic.webp 1x\""));
        assert!(result.contains("src=\"pic.jpg\""));
    }

    #[test]
    fn breaks_equal_article_scores_deterministically() {
        let html = format!(
            "<html><head></head><body>\
             <div><div><div><div><p>Alpha. {0}</p><p>{0}</p></div></div></div></div>\
             <div><div><div><div><p>Bravo. {0}</p><p>{0}</p></div></div></div></div>\
             </body></html>",
            PARAGRAPH
        );

        for _ in 0..20 {
            let result = simplify(&html, false);
            assert!(result.contains("Alpha."));
            assert!(!result.contains("Bravo."));
        }
    }

    #[test]
    fn keeps_article_inside_unlikely_layout_wrappers_while_dropping_comments() {
        let html = format!(
            "<html><head></head><body>\
             <div id=\"ad-portal\"><div class=\"site_header\">\
             <article><p>Main story. {0}</p><p>{0}</p></article>\
             </div></div>\
             <div id=\"comments\"><article class=\"comment-body\">\
             <p>Reader comment. {0}</p><p>{0}</p></article></div>\
             </body></html>",
            PARAGRAPH
        );

        let result = simplify(&html, false);

        assert!(result.contains("Main story."));
        assert!(!result.contains("Reader comment."));
    }

    #[test]
    fn retries_without_unlikely_stripping_when_page_would_be_empty() {
        let grid_page = format!(
            "<html><head></head><body>\
             <nav><a href=\"/\">Home</a></nav>\
             <div class=\"two-col-sidebar-right\"><div><p>Grid article. {0}</p><p>{0}</p></div></div>\
             </body></html>",
            PARAGRAPH
        );
        let dom = html::html_to_dom(grid_page.as_bytes(), "".to_string());
        assert!(simplify_document(&dom, false));
        let result = String::from_utf8_lossy(&html::serialize_document(
            dom,
            "".to_string(),
            &MonolithOptions::default(),
        ))
        .to_string();
        assert!(result.contains("Grid article."));
        assert!(!result.contains("Home"));

        let thread_page = format!(
            "<html><head></head><body>\
             <div class=\"comment-tree\">\
             <div class=\"comment\"><p>First reply. {0}</p></div>\
             <div class=\"comment\"><p>Second reply. {0}</p></div>\
             </div></body></html>",
            PARAGRAPH
        );
        let dom = html::html_to_dom(thread_page.as_bytes(), "".to_string());
        assert!(simplify_document(&dom, false));
        let result = String::from_utf8_lossy(&html::serialize_document(
            dom,
            "".to_string(),
            &MonolithOptions::default(),
        ))
        .to_string();
        assert!(result.contains("First reply."));
        assert!(result.contains("Second reply."));
    }

    #[test]
    fn keeps_mislabelled_wrapper_with_direct_prose_paragraphs() {
        let html = format!(
            "<html><head></head><body><article>\
             <div id=\"share-btns-wrapper\">\
             <p>Article lead. {0}</p><p>{0}</p>\
             <div class=\"widget-gallery\"><ul><li><p>Gallery caption. {0}</p></li></ul></div>\
             </div></article></body></html>",
            PARAGRAPH
        );

        let result = simplify(&html, false);

        assert!(result.contains("Article lead."));
        assert!(!result.contains("Gallery caption."));
    }

    #[test]
    fn promotes_across_intermediate_wrappers_for_multi_section_articles() {
        let html = format!(
            "<html><head></head><body><div class=\"col-main\">\
             <div class=\"step\"><div class=\"step-content\"><span>Step 1</span><div class=\"content\"><p>First step. {0}</p></div></div></div>\
             <div class=\"step\"><div class=\"step-content\"><span>Step 2</span><div class=\"content\"><p>Second step. {0}</p></div></div></div>\
             <div class=\"step\"><div class=\"step-content\"><span>Step 3</span><div class=\"content\"><p>Third step. {0}</p></div></div></div>\
             </div></body></html>",
            PARAGRAPH
        );

        let result = simplify(&html, false);

        assert!(result.contains("First step."));
        assert!(result.contains("Second step."));
        assert!(result.contains("Third step."));
    }

    #[test]
    fn scores_and_keeps_short_cjk_articles() {
        let p =
            "東京の天気は晴れで、風が穏やかに吹いており、公園では多くの人が散歩を楽しんでいる。";
        let html = format!(
            "<html><head><title>記事</title></head><body>\
             <nav><a href=\"/\">ホーム</a></nav>\
             <div class=\"content\"><p>{p}</p><p>{p}</p><p>{p}</p><p>{p}</p></div>\
             <footer>フッター</footer></body></html>"
        );

        let dom = html::html_to_dom(html.as_bytes(), "".to_string());
        assert!(simplify_document(&dom, false));
        let result = String::from_utf8_lossy(&html::serialize_document(
            dom,
            "".to_string(),
            &MonolithOptions::default(),
        ))
        .to_string();

        assert_eq!(result.matches("東京の天気").count(), 4);
        assert!(!result.contains("ホーム"));
        assert!(!result.contains("フッター"));
    }

    #[test]
    fn keeps_tags_in_highlighted_code() {
        let html = format!(
            "<html><head></head><body><main><h1>Buttons</h1><p>{0}</p>\
             <pre><code class=\"hljs\"><span class=\"hljs-tag\">&lt;<span class=\"hljs-name\">button</span>&gt;</span>\
             Send<span class=\"hljs-tag\">&lt;/<span class=\"hljs-name\">button</span>&gt;</span></code></pre>\
             <p>{0}</p><p>Use <code><span class=\"token tag\">&lt;input&gt;</span></code> instead.</p>\
             <p class=\"tags\">Tagged</p></main></body></html>",
            PARAGRAPH
        );

        let result = simplify(&html, false);

        assert!(result.contains(
            "<pre><code><span>&lt;<span>button</span>&gt;</span>\
             Send<span>&lt;/<span>button</span>&gt;</span></code></pre>"
        ));
        assert!(result.contains("Use <code><span>&lt;input&gt;</span></code> instead."));
        assert!(!result.contains("Tagged"));
    }

    #[test]
    fn keeps_headings_named_after_their_text() {
        let html = format!(
            "<html><head></head><body><div class=\"header\">Menu</div><main>\
             <h1 id=\"a\"><a class=\"header\" href=\"#a\">Installation</a></h1><p>{0}</p>\
             <h2 id=\"b\" class=\"section-header\">Linux</h2><p>{0}</p>\
             <h2 id=\"related-work\">Related work</h2><p>{0}</p>\
             <h3 class=\"related-header\">See also</h3></main></body></html>",
            PARAGRAPH
        );

        let result = simplify(&html, false);

        assert!(result.contains("<h1 id=\"a\"><a href=\"#a\">Installation</a></h1>"));
        assert!(result.contains("<h2 id=\"b\">Linux</h2>"));
        assert!(result.contains("<h2 id=\"related-work\">Related work</h2>"));
        assert!(!result.contains("Menu"));
        assert!(!result.contains("See also"));
    }

    #[test]
    fn normalizes_quirks_doctype_to_standards_mode() {
        let html = format!(
            "<!DOCTYPE HTML PUBLIC \"-//W3C//DTD HTML 4.01 Transitional//EN\">\
             <html><head><title>Old</title></head><body><article><p>{0}</p><p>{0}</p></article></body></html>",
            PARAGRAPH
        );

        let result = simplify(&html, true);

        assert!(result.starts_with("<!DOCTYPE html><html>"), "{result}");
    }
}
