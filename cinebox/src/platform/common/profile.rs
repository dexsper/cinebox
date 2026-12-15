//! What the screen and the input are like, as far as the layout cares.

/// How the user reaches a widget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Navigation {
    /// Mouse or touchpad: hover, click, wheel.
    Pointer,
    /// A remote's D-pad or a keyboard's arrows move a visible focus; OK or Enter activates.
    Directional,
}

/// Who owns the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Windowing {
    /// The app draws its own title bar and can be moved, resized and made fullscreen.
    Desktop,
    /// The OS shows the app full screen. Back from the first screen leaves the
    /// app, and playback pauses while the app is hidden.
    System,
}

/// How far the viewer sits from the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Viewing {
    /// At a desk, or the device in hand.
    Near,
    /// Across the room: the header and its search are set larger.
    Far,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Profile {
    pub navigation: Navigation,
    pub windowing: Windowing,
    pub viewing: Viewing,
    /// The screen may crop the picture's edges (TV overscan); the user
    /// calibrates how much.
    pub overscan: bool,
    /// A keyboard's arrows switch to directional navigation until the mouse is used again.
    pub arrow_keys: bool,
    /// Logical width the layout is scaled to, where the OS density alone gets it wrong.
    pub layout_width: Option<f32>,
}

impl Profile {
    #[must_use]
    pub const fn desktop() -> Self {
        Self {
            navigation: Navigation::Pointer,
            windowing: Windowing::Desktop,
            viewing: Viewing::Near,
            overscan: false,
            arrow_keys: true,
            layout_width: None,
        }
    }

    /// 1080p TVs report density 2.0, which alone leaves 960x540 points.
    #[must_use]
    pub const fn tv() -> Self {
        Self {
            navigation: Navigation::Directional,
            windowing: Windowing::System,
            viewing: Viewing::Far,
            overscan: true,
            arrow_keys: false,
            layout_width: Some(1280.0),
        }
    }

    /// A phone or tablet: touch, full screen, held in hand. The OS density
    /// sets the scale, and there is no overscan to calibrate.
    #[must_use]
    pub const fn handheld() -> Self {
        Self {
            navigation: Navigation::Pointer,
            windowing: Windowing::System,
            viewing: Viewing::Near,
            overscan: false,
            arrow_keys: false,
            layout_width: None,
        }
    }

    #[must_use]
    pub fn is_directional(self) -> bool {
        self.navigation == Navigation::Directional
    }

    #[must_use]
    pub fn is_far(self) -> bool {
        self.viewing == Viewing::Far
    }

    #[must_use]
    pub fn is_desktop_window(self) -> bool {
        self.windowing == Windowing::Desktop
    }

    /// A phone or tablet held in hand: touch, full screen. Layouts for small
    /// screens are only ever chosen here, so the TV and desktop keep theirs.
    #[must_use]
    pub fn is_handheld(self) -> bool {
        self.navigation == Navigation::Pointer && self.windowing == Windowing::System
    }

    /// The OS has a Back of its own (a remote's key, a system bar), so the
    /// app draws none.
    #[must_use]
    pub fn has_system_back(self) -> bool {
        self.windowing == Windowing::System
    }
}

impl Default for Profile {
    fn default() -> Self {
        Self::desktop()
    }
}
