//! Release manifests embedded in ax: what each aio-rs release's crates
//! had, generated from its tags by `scripts/release-table`. Do not edit.

/// One released aio-rs: its crates' features, from its manifests.
#[derive(Debug)]
#[allow(dead_code)]
pub struct Release {
    pub version: &'static str,
    pub aio: &'static [&'static str],
    pub shell: &'static [&'static str],
}

/// Every release, oldest first.
pub const RELEASES: &[Release] = &[
    Release {
        version: "0.1.0",
        aio: &[
            "br", "compat", "default", "dev", "imbl", "kit", "net", "oidc", "outbound", "server", "testing", "tls",
            "video", "web",
        ],
        shell: &["dev", "web"],
    },
    Release {
        version: "0.2.0",
        aio: &[
            "air", "br", "compat", "default", "dev", "imbl", "kit", "net", "oidc", "outbound", "server", "testing",
            "tls", "video", "web",
        ],
        shell: &["air", "default", "dev", "native-splash", "web"],
    },
    Release {
        version: "0.3.0",
        aio: &[
            "air", "br", "compat", "default", "dev", "imbl", "kit", "net", "oidc", "outbound", "server", "testing",
            "tls", "video", "web",
        ],
        shell: &["air", "default", "dev", "native-splash", "updates", "web"],
    },
    Release {
        version: "0.4.0",
        aio: &[
            "air", "br", "compat", "default", "dev", "imbl", "kit", "net", "oidc", "outbound", "server", "testing",
            "tls", "updates", "video", "web",
        ],
        shell: &["air", "default", "dev", "native-splash", "updates", "web"],
    },
    Release {
        version: "0.4.1",
        aio: &[
            "air", "br", "compat", "default", "dev", "imbl", "kit", "net", "oidc", "outbound", "server", "testing",
            "tls", "updates", "video", "web",
        ],
        shell: &["air", "default", "dev", "native-splash", "updates", "web"],
    },
    Release {
        version: "0.4.2",
        aio: &[
            "air", "br", "compat", "default", "dev", "imbl", "kit", "net", "oidc", "outbound", "server", "testing",
            "tls", "updates", "video", "web",
        ],
        shell: &["air", "default", "dev", "native-splash", "updates", "web"],
    },
    Release {
        version: "0.5.0",
        aio: &[
            "air", "br", "compat", "default", "dev", "draw", "imbl", "kit", "net", "oidc", "outbound", "secrets",
            "server", "testing", "tls", "updates", "usb", "video", "web",
        ],
        shell: &["air", "default", "dev", "door", "native-splash", "updates", "web"],
    },
    Release {
        version: "0.6.0",
        aio: &[
            "air", "br", "compat", "default", "dev", "draw", "imbl", "kit", "net", "oidc", "outbound", "peer",
            "secrets", "server", "testing", "tls", "updates", "usb", "video", "web",
        ],
        shell: &["air", "default", "dev", "door", "native-splash", "port", "updates", "web"],
    },
    Release {
        version: "0.6.1",
        aio: &[
            "air", "br", "compat", "default", "dev", "draw", "imbl", "kit", "net", "oidc", "outbound", "peer",
            "secrets", "server", "testing", "tls", "updates", "usb", "video", "web",
        ],
        shell: &["air", "default", "dev", "door", "native-splash", "port", "updates", "web"],
    },
    Release {
        version: "0.6.2",
        aio: &[
            "air", "br", "compat", "default", "dev", "draw", "imbl", "kit", "net", "oidc", "outbound", "peer",
            "secrets", "server", "testing", "tls", "updates", "usb", "video", "web",
        ],
        shell: &["air", "default", "dev", "door", "native-splash", "port", "updates", "web"],
    },
    Release {
        version: "0.6.3",
        aio: &[
            "air", "br", "compat", "default", "dev", "draw", "imbl", "kit", "net", "oidc", "outbound", "peer",
            "secrets", "server", "testing", "tls", "updates", "usb", "video", "web",
        ],
        shell: &["air", "default", "dev", "door", "native-splash", "port", "updates", "web"],
    },
    Release {
        version: "0.6.4",
        aio: &[
            "air", "br", "compat", "default", "dev", "draw", "imbl", "kit", "net", "oidc", "outbound", "peer",
            "secrets", "server", "testing", "tls", "updates", "usb", "video", "web",
        ],
        shell: &["air", "default", "dev", "door", "native-splash", "port", "updates", "web"],
    },
    Release {
        version: "0.6.5",
        aio: &[
            "air", "br", "compat", "default", "dev", "draw", "imbl", "kit", "net", "oidc", "outbound", "peer",
            "secrets", "server", "testing", "tls", "updates", "usb", "video", "web",
        ],
        shell: &["air", "default", "dev", "door", "native-splash", "port", "updates", "web"],
    },
    Release {
        version: "0.6.6",
        aio: &[
            "air", "br", "compat", "default", "dev", "draw", "imbl", "kit", "net", "oidc", "outbound", "peer",
            "secrets", "server", "testing", "tls", "updates", "usb", "video", "web",
        ],
        shell: &["air", "default", "dev", "door", "native-splash", "port", "updates", "web"],
    },
    Release {
        version: "0.7.0",
        aio: &[
            "air", "br", "compat", "default", "dev", "draw", "imbl", "kit", "net", "oidc", "outbound", "peer",
            "secrets", "server", "testing", "tls", "updates", "usb", "video", "web",
        ],
        shell: &["air", "default", "dev", "door", "native-splash", "port", "updates", "web"],
    },
    Release {
        version: "0.7.1",
        aio: &[
            "air", "br", "compat", "default", "dev", "draw", "imbl", "kit", "net", "oidc", "outbound", "peer",
            "secrets", "server", "testing", "tls", "updates", "usb", "video", "web",
        ],
        shell: &["air", "default", "dev", "door", "native-splash", "port", "updates", "web"],
    },
    Release {
        version: "0.7.2",
        aio: &[
            "air", "br", "compat", "default", "dev", "draw", "imbl", "kit", "net", "oidc", "outbound", "peer",
            "secrets", "server", "testing", "tls", "updates", "usb", "video", "web",
        ],
        shell: &["air", "default", "dev", "door", "native-splash", "port", "updates", "web"],
    },
    Release {
        version: "0.8.0",
        aio: &[
            "air", "br", "compat", "default", "dev", "draw", "imbl", "kit", "net", "oidc", "outbound", "peer",
            "secrets", "server", "testing", "tls", "unstable", "updates", "usb", "video", "web",
        ],
        shell: &["air", "default", "dev", "door", "native-splash", "port", "updates", "web"],
    },
    Release {
        version: "0.8.1",
        aio: &[
            "air", "br", "compat", "default", "dev", "draw", "imbl", "kit", "net", "oidc", "outbound", "peer",
            "secrets", "server", "testing", "tls", "unstable", "updates", "usb", "video", "web",
        ],
        shell: &["air", "default", "dev", "door", "native-splash", "port", "updates", "web"],
    },
    Release {
        version: "0.8.2",
        aio: &[
            "air", "br", "compat", "default", "dev", "draw", "imbl", "kit", "net", "oidc", "outbound", "peer",
            "secrets", "server", "testing", "tls", "unstable", "updates", "usb", "video", "web",
        ],
        shell: &["air", "default", "dev", "door", "native-splash", "port", "updates", "web"],
    },
    Release {
        version: "0.8.3",
        aio: &[
            "air", "br", "compat", "default", "dev", "draw", "imbl", "kit", "net", "oidc", "outbound", "peer",
            "secrets", "server", "testing", "tls", "unstable", "updates", "usb", "video", "web",
        ],
        shell: &["air", "default", "dev", "door", "native-splash", "port", "updates", "web"],
    },
    Release {
        version: "0.8.4",
        aio: &[
            "air", "br", "compat", "default", "dev", "draw", "imbl", "kit", "net", "oidc", "outbound", "peer",
            "secrets", "server", "testing", "tls", "unstable", "updates", "usb", "video", "web",
        ],
        shell: &["air", "default", "dev", "door", "native-splash", "port", "updates", "web"],
    },
    Release {
        version: "0.8.5",
        aio: &[
            "air", "br", "compat", "default", "dev", "draw", "imbl", "kit", "net", "oidc", "outbound", "peer",
            "secrets", "server", "testing", "tls", "unstable", "updates", "usb", "video", "web",
        ],
        shell: &["air", "default", "dev", "door", "native-splash", "port", "updates", "web"],
    },
];

/// aio features: the first release that had each.
#[allow(dead_code)]
pub const AIO_SINCE: &[(&str, &str)] = &[
    ("air", "0.2.0"),
    ("br", "0.1.0"),
    ("compat", "0.1.0"),
    ("default", "0.1.0"),
    ("dev", "0.1.0"),
    ("draw", "0.5.0"),
    ("imbl", "0.1.0"),
    ("kit", "0.1.0"),
    ("net", "0.1.0"),
    ("oidc", "0.1.0"),
    ("outbound", "0.1.0"),
    ("peer", "0.6.0"),
    ("secrets", "0.5.0"),
    ("server", "0.1.0"),
    ("testing", "0.1.0"),
    ("tls", "0.1.0"),
    ("unstable", "0.8.0"),
    ("updates", "0.4.0"),
    ("usb", "0.5.0"),
    ("video", "0.1.0"),
    ("web", "0.1.0"),
];

/// aio-shell features: the first release that had each.
pub const SHELL_SINCE: &[(&str, &str)] = &[
    ("air", "0.2.0"),
    ("default", "0.2.0"),
    ("dev", "0.1.0"),
    ("door", "0.5.0"),
    ("native-splash", "0.2.0"),
    ("port", "0.6.0"),
    ("updates", "0.3.0"),
    ("web", "0.1.0"),
];
