// QA only. Request the exact Authenticode policy status without displaying UI,
// fetching trust material from the network or adding a certificate to a store.
using System;
using System.Runtime.InteropServices;

namespace TaomniCefQa {
  public static class Authenticode {
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct FileInfo {
      public uint Size;
      [MarshalAs(UnmanagedType.LPWStr)] public string Path;
      public IntPtr Handle, KnownSubject;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct Data {
      public uint Size;
      public IntPtr Policy, Client;
      public uint Ui, Revocation, Choice;
      public IntPtr File;
      public uint StateAction;
      public IntPtr State, Url;
      public uint Flags, Context;
      public IntPtr Settings;
    }

    [DllImport("wintrust.dll", ExactSpelling = true)]
    [DefaultDllImportSearchPaths(DllImportSearchPath.System32)]
    private static extern uint WinVerifyTrust(IntPtr hwnd, ref Guid action, ref Data data);

    public static string Verify(string path) {
      var policy = new Guid("00AAC56B-CD44-11d0-8CC2-00C04FC295EE");
      var file = new FileInfo { Size = (uint)Marshal.SizeOf<FileInfo>(), Path = path };
      var data = new Data {
        Size = (uint)Marshal.SizeOf<Data>(),
        Ui = 2,                        // WTD_UI_NONE
        Choice = 1,                    // WTD_CHOICE_FILE
        Flags = 0x1000,                // WTD_CACHE_ONLY_URL_RETRIEVAL
        File = Marshal.AllocHGlobal((int)file.Size)
      };
      try {
        Marshal.StructureToPtr(file, data.File, false);
        return WinVerifyTrust(new IntPtr(-1), ref policy, ref data).ToString("X8");
      } finally {
        Marshal.DestroyStructure<FileInfo>(data.File);
        Marshal.FreeHGlobal(data.File);
      }
    }
  }
}
