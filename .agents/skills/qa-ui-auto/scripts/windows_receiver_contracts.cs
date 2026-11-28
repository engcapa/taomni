using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Threading;

public static class QaReceiverContracts {
    [StructLayout(LayoutKind.Sequential)] private struct Point { public int x, y; }
    [StructLayout(LayoutKind.Sequential)] private struct Message {
        public IntPtr hwnd; public uint message; public UIntPtr wParam;
        public IntPtr lParam; public uint time; public Point pt; public uint extra;
    }
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] private static extern IntPtr CreateWindowEx(
        uint exStyle, string className, string text, uint style, int x, int y, int width, int height,
        IntPtr parent, IntPtr menu, IntPtr instance, IntPtr parameter);
    [DllImport("user32.dll")] private static extern bool DestroyWindow(IntPtr window);
    [DllImport("user32.dll")] private static extern bool EnableWindow(IntPtr window, bool enabled);
    [DllImport("user32.dll")] private static extern bool PeekMessage(out Message message, IntPtr window, uint first, uint last, uint remove);
    [DllImport("user32.dll")] private static extern bool TranslateMessage(ref Message message);
    [DllImport("user32.dll")] private static extern IntPtr DispatchMessage(ref Message message);

    private sealed class Receiver : IDisposable {
        public IntPtr Root, Edit;
        private readonly ManualResetEvent ready = new ManualResetEvent(false);
        private readonly ManualResetEvent stop = new ManualResetEvent(false);
        private readonly Thread thread;
        private Exception failure;
        public Receiver(bool transient) {
            thread = new Thread(() => {
                try {
                    // Real Win32 windows, outside the visible desktop, without
                    // activation, focus, global input or a personal profile.
                    Root = CreateWindowEx(0x08000080, "STATIC", "Taomni QA receiver contract", 0x90000000,
                        -10000, -10000, 360, 120, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero);
                    Edit = CreateWindowEx(0, "Edit", "unchanged", 0x50000080, 10, 10, 240, 24,
                        Root, new IntPtr(1152), IntPtr.Zero, IntPtr.Zero);
                    if (Root == IntPtr.Zero || Edit == IntPtr.Zero) throw new Exception("Fixture windows were not created");
                    EnableWindow(Edit, false);
                    ready.Set();
                    var clock = Stopwatch.StartNew();
                    bool enabled = false;
                    while (!stop.WaitOne(5)) {
                        Message message;
                        while (PeekMessage(out message, IntPtr.Zero, 0, 0, 1)) {
                            TranslateMessage(ref message);
                            DispatchMessage(ref message);
                        }
                        if (transient && !enabled && clock.ElapsedMilliseconds >= 150) {
                            EnableWindow(Edit, true);
                            enabled = true;
                        }
                    }
                } catch (Exception error) { failure = error; ready.Set(); }
                finally { if (Root != IntPtr.Zero) DestroyWindow(Root); }
            });
            thread.SetApartmentState(ApartmentState.STA);
            thread.Start();
            if (!ready.WaitOne(3000)) throw new Exception("Fixture window creation timed out");
            if (failure != null) throw failure;
        }
        public void Dispose() {
            stop.Set();
            if (!thread.Join(3000)) throw new Exception("Fixture windows did not close");
            ready.Dispose(); stop.Dispose();
        }
    }

    private static Exception Check(Type helper, IntPtr root, IntPtr edit, uint pid) {
        var method = helper.GetMethod("CheckReceiver", BindingFlags.NonPublic | BindingFlags.Static);
        if (method == null) throw new Exception("Production receiver guard is missing");
        try { method.Invoke(null, new object[] { root, edit, pid }); return null; }
        catch (TargetInvocationException error) { return error.InnerException; }
    }

    public static List<Dictionary<string, object>> Run(Type helper) {
        var result = new List<Dictionary<string, object>>();
        uint pid = (uint)Process.GetCurrentProcess().Id;
        using (var field = new Receiver(true)) {
            var clock = Stopwatch.StartNew();
            var error = Check(helper, field.Root, field.Edit, pid);
            if (error != null) throw new Exception("Transient disabled receiver was rejected", error);
            if (clock.ElapsedMilliseconds < 80 || clock.ElapsedMilliseconds > 2000)
                throw new Exception("Receiver did not wait for the real native enable transition");
            var text = (string)helper.GetMethod("Text").Invoke(null, new object[] { field.Edit });
            if (text != "unchanged") throw new Exception("Readiness polling modified the native field");
            result.Add(new Dictionary<string, object> { { "check", "transient-disabled" }, { "passed", true },
                { "elapsedMs", clock.ElapsedMilliseconds }, { "fieldText", text } });
        }
        using (var field = new Receiver(false))
        using (var other = new Receiver(false)) {
            foreach (bool wrongOwner in new bool[] { true, false }) {
                var clock = Stopwatch.StartNew();
                var error = Check(helper, field.Root, wrongOwner ? other.Edit : field.Edit,
                    wrongOwner ? pid : pid + 1);
                if (error == null || !error.Message.Contains("lost its owned filename control") || clock.ElapsedMilliseconds > 500)
                    throw new Exception("Receiver ownership changes must fail immediately");
                result.Add(new Dictionary<string, object> { { "check", wrongOwner ? "wrong-parent" : "wrong-process" },
                    { "passed", true }, { "elapsedMs", clock.ElapsedMilliseconds } });
            }
            var timeoutClock = Stopwatch.StartNew();
            var timeout = Check(helper, field.Root, field.Edit, pid);
            if (timeout == null || !timeout.Message.Contains("stayed unavailable")
                || timeoutClock.ElapsedMilliseconds < 4500 || timeoutClock.ElapsedMilliseconds > 8000)
                throw new Exception("A permanently disabled receiver must stop at the bounded deadline");
            result.Add(new Dictionary<string, object> { { "check", "permanent-disabled" }, { "passed", true },
                { "elapsedMs", timeoutClock.ElapsedMilliseconds } });
        }
        return result;
    }
}
