use crate::chat::panels::{shown, Widths, COLUMN_MIN, DETAILS_MIN, SIDEBAR_MIN};

pub const THREE_PART: (f32, f32) = (960.0, 560.0);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Columns {
    pub sidebar: Option<f32>,
    pub details: Option<f32>,
}

pub fn columns(width: f32, want_sidebar: bool, want_details: bool) -> Columns {
    let details_need = if want_details { DETAILS_MIN } else { 0.0 };
    let sidebar_on = want_sidebar && SIDEBAR_MIN + details_need + COLUMN_MIN <= width;
    let details_on = want_details && DETAILS_MIN + COLUMN_MIN <= width;
    let widths = shown(Widths::default(), sidebar_on, details_on, width);
    Columns {
        sidebar: sidebar_on.then_some(widths.sidebar),
        details: details_on.then_some(widths.details),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_full_width_shows_both_at_the_chat_defaults() {
        let c = columns(THREE_PART.0, true, true);
        assert_eq!(c.sidebar, Some(272.0));
        assert_eq!(c.details, Some(260.0));
    }

    #[test]
    fn a_narrower_sheet_shrinks_both_but_keeps_their_minimums() {
        let c = columns(800.0, true, true);
        let (sidebar, details) = (c.sidebar.unwrap(), c.details.unwrap());
        assert!(sidebar >= SIDEBAR_MIN && details >= DETAILS_MIN);
        assert!(sidebar + details + COLUMN_MIN <= 800.0 + 0.01);
    }

    #[test]
    fn the_sidebar_collapses_first_then_the_details() {
        assert_eq!(
            columns(720.0, true, true),
            Columns {
                sidebar: None,
                details: Some(260.0)
            }
        );
        assert_eq!(
            columns(500.0, true, true),
            Columns {
                sidebar: None,
                details: None
            }
        );
    }

    #[test]
    fn a_part_nobody_wants_never_shows() {
        let c = columns(THREE_PART.0, true, false);
        assert_eq!(c.sidebar, Some(272.0));
        assert_eq!(c.details, None);
        let c = columns(THREE_PART.0, false, false);
        assert_eq!((c.sidebar, c.details), (None, None));
    }
}
