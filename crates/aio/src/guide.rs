//! The guide's pages (`docs/`), so every Rust example in them compiles,
//! and runs unless marked `no_run`, as a doctest of this crate.
//! `scripts/docs-check` fails when a page with Rust in it is missing here.

macro_rules! pages {
    ($($(#[$m:meta])* $name:ident = $path:literal),* $(,)?) => {
        $( $(#[$m])* #[doc = include_str!(concat!("../../../docs/", $path))] pub struct $name; )*
    };
}

pages! {
    Readme = "../README.md",
    #[cfg(feature = "kit")]
    Agents = "agents.md",
    Quickstart = "basics/quickstart.md",
    #[cfg(feature = "kit")]
    Tutorial = "basics/tutorial.md",
    Concepts = "basics/concepts.md",
    Project = "basics/project.md",
    #[cfg(server)]
    Architecture = "basics/architecture.md",
    #[cfg(all(feature = "kit", server))]
    Cookbook = "basics/cookbook.md",
    Versioning = "basics/versioning.md",
    Faq = "basics/faq.md",
    ApiMap = "reference/api.md",
    Cells = "state/cells.md",
    Effects = "state/effects.md",
    Methods = "state/methods.md",
    #[cfg(feature = "kit")]
    LiveData = "state/live-data.md",
    Lifecycle = "state/lifecycle.md",
    Composition = "state/composition.md",
    Scheduling = "state/scheduling.md",
    #[cfg(server)]
    Visibility = "state/visibility.md",
    #[cfg(server)]
    Plugins = "state/plugins.md",
    #[cfg(server)]
    Sync = "state/sync.md",
    Persistence = "persistence/README.md",
    #[cfg(server)]
    PersistenceSql = "persistence/sql.md",
    PersistenceFiles = "persistence/files.md",
    #[cfg(server)]
    Offline = "persistence/offline.md",
    #[cfg(feature = "kit")]
    Views = "ui/views.md",
    #[cfg(feature = "kit")]
    Kit = "ui/kit.md",
    #[cfg(feature = "kit")]
    Routing = "ui/routing.md",
    #[cfg(feature = "kit")]
    Theming = "ui/theming.md",
    #[cfg(feature = "kit")]
    Forms = "ui/forms.md",
    #[cfg(feature = "kit")]
    Animation = "ui/animation.md",
    #[cfg(feature = "kit")]
    Islands = "ui/islands.md",
    #[cfg(feature = "kit")]
    Drawing = "ui/drawing.md",
    #[cfg(feature = "kit")]
    I18n = "ui/i18n.md",
    Release = "build/release.md",
    Targets = "build/targets.md",
    Build = "build/README.md",
    #[cfg(feature = "kit")]
    Dev = "build/dev.md",
    Ci = "build/ci.md",
    Scaling = "build/scaling.md",
    #[cfg(all(feature = "kit", server))]
    Testing = "testing/README.md",
    #[cfg(server)]
    TestingCells = "testing/cells.md",
    #[cfg(all(feature = "kit", server))]
    TestingUi = "testing/ui.md",
    TestingCassettes = "testing/cassettes.md",
    #[cfg(server)]
    TestingMultiApp = "testing/multi-app.md",
    TestingLint = "testing/lint.md",
    Debugging = "debugging/README.md",
    Errors = "debugging/errors.md",
    #[cfg(feature = "kit")]
    TimeTravel = "debugging/time-travel.md",
    Production = "debugging/production.md",
    Feedback = "debugging/feedback.md",
    CliApps = "clients/cli-apps.md",
    #[cfg(feature = "kit")]
    Desktop = "clients/desktop.md",
    #[cfg(feature = "kit")]
    Web = "clients/web.md",
    #[cfg(server)]
    Transports = "clients/transports.md",
    #[cfg(server)]
    Auth = "auth/README.md",
    #[cfg(server)]
    Secrets = "auth/secrets.md",
    #[cfg(feature = "secrets")]
    Keychain = "auth/keychain.md",
    #[cfg(feature = "usb")]
    Usb = "devices/usb.md",
    #[cfg(feature = "kit")]
    Performance = "performance.md",
    #[cfg(feature = "kit")]
    Migration = "migration/README.md",
    MigrationData = "migration/data.md",
    #[cfg(server)]
    MigrationWire = "migration/wire.md",
    #[cfg(feature = "kit")]
    ExWorkflow = "examples/workflow.md",
    #[cfg(server)]
    ExCliService = "examples/cli-service.md",
    #[cfg(all(feature = "kit", server))]
    ExDashboard = "examples/dashboard.md",
    #[cfg(feature = "oidc")]
    ExIntegrations = "examples/integrations.md",
    ExRelay = "examples/relay.md",
}
