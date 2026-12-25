//! Input methods that build one letter from several keys, such as the Korean one.

use gpui_kit::base::input::InputBaseState;
use gpui_kit::component::input::InputModeKind;
use gpui_kit::*;

/// Throws away what Windows still composes. GPUI ends a composition only on its own side: without this the
/// next key would write the old syllable into the emptied box, or into the field that has the focus now.
/// Nothing on the screen is lost, because the text of the field holds the syllable already.
#[cfg(windows)]
pub fn cancel(window: &Window) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::Input::Ime::{
        CPS_CANCEL, GCS_COMPSTR, ImmGetCompositionStringW, ImmGetContext, ImmNotifyIME, ImmReleaseContext,
        NI_COMPOSITIONSTR,
    };

    let Ok(handle) = HasWindowHandle::window_handle(window) else { return };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else { return };
    let hwnd = HWND(handle.hwnd.get() as *mut _);
    // SAFETY: the window lives, and the context goes back before this returns. Windows answers with messages
    // to this window at once. GPUI skips them, since the app is borrowed here, and it needs none of them:
    // with CPS_COMPLETE instead one of them would type the syllable a second time.
    unsafe {
        let context = ImmGetContext(hwnd);
        if context.is_invalid() {
            return;
        }
        if ImmGetCompositionStringW(context, GCS_COMPSTR, None, 0) > 0 {
            let _ = ImmNotifyIME(context, NI_COMPOSITIONSTR, CPS_CANCEL, 0);
        }
        let _ = ImmReleaseContext(hwnd, context);
    }
}

#[cfg(not(windows))]
pub fn cancel(_: &Window) {}

/// Makes the syllable that is being composed ordinary text, with the caret behind it. A key that changes
/// the text would replace it otherwise.
pub fn settle<M: InputModeKind>(input: &Entity<InputBaseState<M>>, window: &mut Window, cx: &mut App) {
    input.update(cx, |input, cx| {
        if input.is_composing() {
            let end = input.cursor();
            cancel(window);
            input.unmark_text(window, cx);
            input.set_selected_range(end..end, cx);
        }
    });
}

/// Ends a composition when the focus moves on.
#[derive(Default)]
pub struct FocusWatch(Option<WeakFocusHandle>);

impl FocusWatch {
    /// Call it for every frame.
    pub fn check(&mut self, window: &Window, cx: &App) {
        let focused = window.focused(cx).map(|focus| focus.downgrade());
        if focused != self.0 {
            cancel(window);
            self.0 = focused;
        }
    }
}
