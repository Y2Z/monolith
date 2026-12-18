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
    fn embedded_images_keep_matching_attribute_selectors() {
        let mut cmd = crate::cli::monolith();
        let path_html: &Path = Path::new("tests/_data_/attribute-selectors/index.html");

        let out = cmd.arg("-q").arg(path_html.as_os_str()).output().unwrap();

        assert_eq!(
            crate::cli::without_metadata(&out.stdout),
            "\
            <html><head>\n\
            <style>\n\
            img:is([src$=\"logo.svg\"], [data-monolith-matches~=\"0\"]) { outline: 4px solid red; }\n\
            img:is([src^=\"data:\"], [data-monolith-matches~=\"1\"]) { border: 5px solid; }\n\
            </style>\n\
            <meta name=\"robots\" content=\"none\"></head>\n\
            <body>\n\
            <img src=\"data:image/svg+xml,%3Csvg xmlns=%22http://www.w3.org/2000/svg%22 width=%2260%22 height=%2230%22%3E%3C/svg%3E%0A\" alt=\"\" data-monolith-matches=\"0\">\n\
            \n\
            \n\
            </body></html>\n\
            "
        );

        out.assert().code(0);
    }
}
