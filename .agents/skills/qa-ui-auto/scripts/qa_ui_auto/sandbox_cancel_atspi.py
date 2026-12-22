"""Fixed-purpose accessibility helper run only by the native QA case."""
import sys
import time

def cancel(pid):
    import gi
    gi.require_version("Atspi","2.0")
    from gi.repository import Atspi as A
    root=A.get_desktop(0)
    def children(n):return [n.get_child_at_index(i) for i in range(min(512,n.get_child_count()))]
    def descendants(node,limit=6):
        if limit<=0:return
        for child in children(node):
            if child is not None:
                yield child
                yield from descendants(child,limit-1)
    titles={"Browser process sandbox unavailable","浏览器进程沙箱不可用"}
    deadline=time.monotonic()+9
    while time.monotonic()<deadline:
        for app in children(root):
            if app is None or app.get_process_id()!=pid:continue
            for dialog in children(app):
                if dialog is None or dialog.get_role() not in (A.Role.ALERT,A.Role.DIALOG) or dialog.get_name() not in titles:continue
                if not dialog.get_state_set().contains(A.StateType.MODAL):continue
                for button in descendants(dialog):
                    if button.get_role()!=A.Role.PUSH_BUTTON or button.get_name() not in {"Keep blocked","保持阻止"}:continue
                    states=button.get_state_set()
                    if not all(states.contains(k) for k in (A.StateType.SHOWING,A.StateType.FOCUSED,A.StateType.SENSITIVE)):continue
                    for i in range(A.Action.get_n_actions(button)):
                        if A.Action.get_action_name(button,i)=="click" and A.Action.do_action(button,i):return True
        time.sleep(.1)
    return False

if __name__=="__main__":
    if len(sys.argv)!=2 or not sys.argv[1].isdigit() or not cancel(int(sys.argv[1])):sys.exit(1)
    print("kept-blocked")
