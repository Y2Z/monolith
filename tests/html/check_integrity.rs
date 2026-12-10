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
    fn empty_input_sha256() {
        assert!(html::check_integrity(
            "".as_bytes(),
            "sha256-47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU="
        ));
    }

    #[test]
    fn sha256() {
        assert!(html::check_integrity(
            "abcdef0123456789".as_bytes(),
            "sha256-9EWAHgy4mSYsm54hmDaIDXPKLRsLnBX7lZyQ6xISNOM="
        ));
    }

    #[test]
    fn sha384() {
        assert!(html::check_integrity(
            "abcdef0123456789".as_bytes(),
            "sha384-gc9l7omltke8C33bedgh15E12M7RrAQa5t63Yb8APlpe7ZhiqV23+oqiulSJl3Kw"
        ));
    }

    #[test]
    fn sha512() {
        assert!(html::check_integrity(
            "abcdef0123456789".as_bytes(),
            "sha512-zG5B88cYMqcdiMi9gz0XkOFYw2BpjeYdn5V6+oFrMgSNjRpqL7EF8JEwl17ztZbK3N7I/tTwp3kxQbN1RgFBww=="
        ));
    }

    #[test]
    fn multiple_hashes() {
        assert!(html::check_integrity(
            "abcdef0123456789".as_bytes(),
            "sha256-9EWAHgy4mSYsm54hmDaIDXPKLRsLnBX7lZyQ6xISNOM= sha384-gc9l7omltke8C33bedgh15E12M7RrAQa5t63Yb8APlpe7ZhiqV23+oqiulSJl3Kw"
        ));
    }

    #[test]
    fn multiple_hashes_of_strongest_algorithm() {
        assert!(html::check_integrity(
            "abcdef0123456789".as_bytes(),
            "sha512-badhash sha512-zG5B88cYMqcdiMi9gz0XkOFYw2BpjeYdn5V6+oFrMgSNjRpqL7EF8JEwl17ztZbK3N7I/tTwp3kxQbN1RgFBww=="
        ));
    }

    #[test]
    fn weaker_hash_mismatch_is_ignored() {
        assert!(html::check_integrity(
            "abcdef0123456789".as_bytes(),
            "sha256-badhash sha384-gc9l7omltke8C33bedgh15E12M7RrAQa5t63Yb8APlpe7ZhiqV23+oqiulSJl3Kw"
        ));
    }

    #[test]
    fn surrounding_whitespace() {
        assert!(html::check_integrity(
            "abcdef0123456789".as_bytes(),
            "\n    sha384-gc9l7omltke8C33bedgh15E12M7RrAQa5t63Yb8APlpe7ZhiqV23+oqiulSJl3Kw\n"
        ));
    }

    #[test]
    fn options() {
        assert!(html::check_integrity(
            "abcdef0123456789".as_bytes(),
            "sha256-9EWAHgy4mSYsm54hmDaIDXPKLRsLnBX7lZyQ6xISNOM=?foo=bar"
        ));
    }

    #[test]
    fn unknown_algorithm_next_to_known_one() {
        assert!(html::check_integrity(
            "abcdef0123456789".as_bytes(),
            "md5-badhash sha256-9EWAHgy4mSYsm54hmDaIDXPKLRsLnBX7lZyQ6xISNOM="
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
    use monolith::html;

    #[test]
    fn empty_hash() {
        assert!(!html::check_integrity("abcdef0123456789".as_bytes(), ""));
    }

    #[test]
    fn empty_input_empty_hash() {
        assert!(!html::check_integrity("".as_bytes(), ""));
    }

    #[test]
    fn sha256() {
        assert!(!html::check_integrity(
            "abcdef0123456789".as_bytes(),
            "sha256-badhash"
        ));
    }

    #[test]
    fn sha384() {
        assert!(!html::check_integrity(
            "abcdef0123456789".as_bytes(),
            "sha384-badhash"
        ));
    }

    #[test]
    fn sha512() {
        assert!(!html::check_integrity(
            "abcdef0123456789".as_bytes(),
            "sha512-badhash"
        ));
    }

    #[test]
    fn strongest_hash_mismatch() {
        assert!(!html::check_integrity(
            "abcdef0123456789".as_bytes(),
            "sha256-9EWAHgy4mSYsm54hmDaIDXPKLRsLnBX7lZyQ6xISNOM= sha512-badhash"
        ));
    }

    #[test]
    fn unknown_algorithm() {
        assert!(!html::check_integrity(
            "abcdef0123456789".as_bytes(),
            "md5-badhash"
        ));
    }

    #[test]
    fn strongest_hash_mismatch_with_uppercase_algorithm() {
        assert!(!html::check_integrity(
            "abcdef0123456789".as_bytes(),
            "sha256-9EWAHgy4mSYsm54hmDaIDXPKLRsLnBX7lZyQ6xISNOM= SHA512-badhash"
        ));
    }

    #[test]
    fn strongest_algorithm_without_hash() {
        assert!(!html::check_integrity(
            "abcdef0123456789".as_bytes(),
            "sha256-9EWAHgy4mSYsm54hmDaIDXPKLRsLnBX7lZyQ6xISNOM= sha512"
        ));
    }
}
