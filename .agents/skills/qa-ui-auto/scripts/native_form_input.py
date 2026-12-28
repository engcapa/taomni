"""Existing ordinary non-bridge form input, separate from original browser chrome ownership."""
import json
import os
import platform
import time
from native_webdriver_transport import WebDriverError


def fill_control(self, selector, element, text):
    # WebDriver /clear unfocuses form controls. Blur-committing inputs
    # (path breadcrumbs, rename fields) disappear before /value arrives.
    # Select and replace through keyboard input while retaining focus.
    # WebKit's coordinate click can also hit a neighbouring status row
    # while an auto-focused input is moving during layout. Focus the
    # resolved control without a pointer action, then use real keys.
    self.focus(selector, element=element)
    if platform.system() == "Linux" and os.environ.get("GDK_BACKEND", "").split(",")[0] == "wayland":
        self._select_wayland_fill_input(selector)
    else:
        self.press_combo("Mod+a")
    self.press_combo("Backspace")
    if not text:
        # Empty password /value requests are rejected by WebKitWebDriver.
        # The real select-all/backspace path already clears the control;
        # observe completion without sending another text request.
        probe = (f"const el = document.querySelector({json.dumps(selector)});"
                 "return !!el && el.value === ''; ")
        end = time.monotonic() + 5
        while self.execute(probe) is not True:
            if time.monotonic() >= end:
                raise WebDriverError(f"input did not clear its existing value: {selector}")
            time.sleep(0.05)
        return f"filled {selector}"
    password_input = platform.system() == "Linux" and self.execute(
        f"const el = document.querySelector({json.dumps(selector)});"
        "return el instanceof HTMLInputElement && el.type === 'password';"
    ) is True
    if password_input:
        # Password authentication requires exact bytes. WebKit has changed
        # shifted characters after modifier drags, so validate its string
        # input before allowing the fixture to submit the form.
        self.request("POST", self.element_path(element, "/value"), {"text": text})
        check = (
            f"const el = document.querySelector({json.dumps(selector)});"
            f"return el instanceof HTMLInputElement && el.value === {json.dumps(text)};"
        )
        if self.execute(check) is not True:
            # The same mapping can affect /value after modifier drags.
            # Paste through the OS clipboard instead of translating keys.
            self._paste_linux_password(selector, text, check)
    else:
        self.type_text(text)
        self._keep_control_value_exact(selector, text)
    return f"filled {selector}"
