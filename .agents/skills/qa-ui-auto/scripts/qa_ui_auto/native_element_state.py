"""Get presence and rendered visibility atomically in the active document."""
import json
from pathlib import Path


_OBSERVE = Path(__file__).with_suffix(".js").read_text(encoding="utf-8")


def observe(session, selector: str) -> tuple[bool, bool]:
    from tauri_webdriver import selector_strategy

    using, value = selector_strategy(selector)
    query = (f"document.evaluate({json.dumps(value)},document,null,"
             "XPathResult.FIRST_ORDERED_NODE_TYPE,null).singleNodeValue"
             if using == "xpath" else f"document.querySelector({json.dumps(value)})")
    state = session.execute(f"return ({_OBSERVE})({query});")
    if not isinstance(state, dict) or any(type(state.get(k)) is not bool
                                          for k in ("found", "visible")):
        raise ValueError("native visibility observation unavailable")
    return state["found"], state["visible"]
