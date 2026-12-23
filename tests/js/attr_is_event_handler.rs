//  ██████╗  █████╗ ███████╗███████╗██╗███╗   ██╗ ██████╗
//  ██╔══██╗██╔══██╗██╔════╝██╔════╝██║████╗  ██║██╔════╝
//  ██████╔╝███████║███████╗███████╗██║██╔██╗ ██║██║  ███╗
//  ██╔═══╝ ██╔══██║╚════██║╚════██║██║██║╚██╗██║██║   ██║
//  ██║     ██║  ██║███████║███████║██║██║ ╚████║╚██████╔╝
//  ╚═╝     ╚═╝  ╚═╝╚══════╝╚══════╝╚═╝╚═╝  ╚═══╝ ╚═════╝

#[cfg(test)]
mod passing {
    use monolith::js;

    #[test]
    fn onblur_camelcase() {
        assert!(js::attr_is_event_handler("onBlur"));
    }

    #[test]
    fn onclick_lowercase() {
        assert!(js::attr_is_event_handler("onclick"));
    }

    #[test]
    fn onclick_camelcase() {
        assert!(js::attr_is_event_handler("onClick"));
    }

    #[test]
    fn handlers_from_other_specs() {
        for name in [
            "onanimationend",
            "onbeforeinput",
            "onbeforetoggle",
            "onbegin",
            "onfocusin",
            "onpointerdown",
            "onscrollend",
            "onselectstart",
            "ontouchstart",
            "ontransitionend",
        ] {
            assert!(js::attr_is_event_handler(name), "{name}");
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
    use monolith::js;

    #[test]
    fn href() {
        assert!(!js::attr_is_event_handler("href"));
    }

    #[test]
    fn empty_string() {
        assert!(!js::attr_is_event_handler(""));
    }

    #[test]
    fn class() {
        assert!(!js::attr_is_event_handler("class"));
    }
}
