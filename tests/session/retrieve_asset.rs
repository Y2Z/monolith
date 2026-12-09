//  ██████╗  █████╗ ███████╗███████╗██╗███╗   ██╗ ██████╗
//  ██╔══██╗██╔══██╗██╔════╝██╔════╝██║████╗  ██║██╔════╝
//  ██████╔╝███████║███████╗███████╗██║██╔██╗ ██║██║  ███╗
//  ██╔═══╝ ██╔══██║╚════██║╚════██║██║██║╚██╗██║██║   ██║
//  ██║     ██║  ██║███████║███████║██║██║ ╚████║╚██████╔╝
//  ╚═╝     ╚═╝  ╚═╝╚══════╝╚══════╝╚═╝╚═╝  ╚═══╝ ╚═════╝

#[cfg(test)]
mod passing {
    use reqwest::Url;
    use std::env;

    use monolith::core::MonolithOptions;
    use monolith::session::Session;
    use monolith::url;

    #[test]
    fn read_data_url() {
        let options = MonolithOptions {
            silent: true,
            ..Default::default()
        };

        let mut session: Session = Session::new(None, None, options).unwrap();

        // If both source and target are data URLs,
        //  ensure the result contains target data URL
        let (data, final_url, media_type, charset) = session
            .retrieve_asset(
                &Url::parse("data:text/html;base64,c291cmNl").unwrap(),
                &Url::parse("data:text/html;base64,dGFyZ2V0").unwrap(),
            )
            .unwrap();
        assert_eq!(&media_type, "text/html");
        assert_eq!(&charset, "");
        assert_eq!(
            url::create_data_url(&media_type, &charset, data, &final_url, None),
            "data:text/html,target",
        );
        assert_eq!(
            final_url,
            Url::parse("data:text/html;base64,dGFyZ2V0").unwrap(),
        );
    }

    #[test]
    fn read_local_file_with_file_url_parent() {
        let options = MonolithOptions {
            silent: true,
            ..Default::default()
        };

        let mut session: Session = Session::new(None, None, options).unwrap();

        let file_url_protocol: &str = if cfg!(windows) { "file:///" } else { "file://" };

        // Inclusion of local assets from local sources should be allowed
        let cwd = env::current_dir().unwrap();
        let (data, final_url, media_type, charset) = session
            .retrieve_asset(
                &Url::parse(&format!(
                    "{file}{cwd}/tests/_data_/basic/local-file.html",
                    file = file_url_protocol,
                    cwd = cwd.to_str().unwrap()
                ))
                .unwrap(),
                &Url::parse(&format!(
                    "{file}{cwd}/tests/_data_/basic/local-script.js",
                    file = file_url_protocol,
                    cwd = cwd.to_str().unwrap()
                ))
                .unwrap(),
            )
            .unwrap();
        assert_eq!(&media_type, "text/javascript");
        assert_eq!(&charset, "");
        let data_url = "data:text/javascript,document.body.style.backgroundColor = %22green%22;%0Adocument.body.style.color = %22red%22;%0A";
        assert_eq!(
            url::create_data_url(&media_type, &charset, data, &final_url, None),
            data_url
        );
        assert_eq!(
            final_url,
            Url::parse(&format!(
                "{file}{cwd}/tests/_data_/basic/local-script.js",
                file = file_url_protocol,
                cwd = cwd.to_str().unwrap()
            ))
            .unwrap()
        );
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
    use reqwest::Url;

    use monolith::core::{MonolithError, MonolithOptions};
    use monolith::session::Session;

    #[test]
    fn reject_invalid_user_agent() {
        let options = MonolithOptions {
            user_agent: Some("bad\r\nheader".to_string()),
            silent: true,
            ..Default::default()
        };

        assert!(matches!(
            Session::new(None, None, options),
            Err(MonolithError::InvalidInput(_))
        ));
    }

    #[test]
    fn read_local_file_with_data_url_parent() {
        let options = MonolithOptions {
            silent: true,
            ..Default::default()
        };

        let mut session: Session = Session::new(None, None, options).unwrap();

        // Inclusion of local assets from data URL sources should not be allowed
        assert!(matches!(
            session.retrieve_asset(
                &Url::parse("data:text/html;base64,SoUrCe").unwrap(),
                &Url::parse("file:///etc/passwd").unwrap(),
            ),
            Err(MonolithError::Blocked(_))
        ));
    }

    #[test]
    fn read_local_file_with_https_parent() {
        let options = MonolithOptions {
            silent: true,
            ..Default::default()
        };

        let mut session: Session = Session::new(None, None, options).unwrap();

        // Inclusion of local assets from remote sources should not be allowed
        assert!(matches!(
            session.retrieve_asset(
                &Url::parse("https://kernel.org/").unwrap(),
                &Url::parse("file:///etc/passwd").unwrap(),
            ),
            Err(MonolithError::Blocked(_))
        ));
    }
}
