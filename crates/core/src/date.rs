//! Dates without a dependency (proleptic Gregorian, Howard Hinnant's
//! algorithms): days since 1970-01-01 to and from a date, this machine's
//! UTC offset at an instant, the local date and its next change, and
//! RFC 3339 text. Instants are ms since the epoch, as `Cx::now` gives.
//! Pure but for [`offset_s`] and what reads it ([`local`], [`local_day`],
//! [`next_day`]): the one thing the OS knows.
//!
//! ```
//! use aio::date;
//!
//! let ms = date::parse_rfc3339("2026-03-09T14:30:00+01:00").unwrap();
//! assert_eq!(date::rfc3339(ms), "2026-03-09T13:30:00.000Z");
//! let day = ms.div_euclid(86_400_000);
//! assert_eq!((date::date(day), date::weekday(day)), ((2026, 3, 9), 1), "a Monday");
//! assert_eq!(date::days(2026, 3, 9), day);
//! // In this machine's zone: today's date, and when it changes.
//! let today = date::local(ms);
//! assert!(date::next_day(ms) > ms && date::local(date::next_day(ms)) != today);
//! ```

pub use aio_i18n::civil::*;
