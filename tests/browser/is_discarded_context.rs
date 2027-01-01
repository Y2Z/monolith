//  ██████╗  █████╗ ███████╗███████╗██╗███╗   ██╗ ██████╗
//  ██╔══██╗██╔══██╗██╔════╝██╔════╝██║████╗  ██║██╔════╝
//  ██████╔╝███████║███████╗███████╗██║██╔██╗ ██║██║  ███╗
//  ██╔═══╝ ██╔══██║╚════██║╚════██║██║██║╚██╗██║██║   ██║
//  ██║     ██║  ██║███████║███████║██║██║ ╚████║╚██████╔╝
//  ╚═╝     ╚═╝  ╚═╝╚══════╝╚══════╝╚═╝╚═╝  ╚═══╝ ╚═════╝

#[cfg(test)]
mod passing {
    use monolith::browser::is_discarded_context;

    #[test]
    fn firefox_discarded_browsing_context_error() {
        assert!(is_discarded_context(
            "Error: DiscardedBrowsingContextError: BrowsingContext does no longer exist"
        ));
    }

    #[test]
    fn bidi_missing_browsing_context_errors() {
        assert!(is_discarded_context("no such frame"));
        assert!(is_discarded_context(
            "No browsing context with id 1234-5678"
        ));
        assert!(is_discarded_context(
            "Browsing context with id 1234-5678 not found"
        ));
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
    use monolith::browser::is_discarded_context;

    #[test]
    fn ordinary_navigation_and_protocol_errors() {
        assert!(!is_discarded_context("Error: NS_ERROR_UNKNOWN_HOST"));
        assert!(!is_discarded_context("Error: NS_ERROR_CONNECTION_REFUSED"));
        assert!(!is_discarded_context("net::ERR_NAME_NOT_RESOLVED"));
        assert!(!is_discarded_context("unknown error"));
    }
}
