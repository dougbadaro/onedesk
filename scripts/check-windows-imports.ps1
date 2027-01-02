param([Parameter(Mandatory)][string]$Executable)

Add-Type -TypeDefinition @'
using System;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;

public static class WindowsImports {
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct ActCtx {
        public uint size, flags;
        public string source;
        public ushort arch, lang;
        public IntPtr directory, resource, application, module;
    }
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern IntPtr CreateActCtx(ref ActCtx context);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool ActivateActCtx(IntPtr context, out IntPtr cookie);
    [DllImport("kernel32.dll")]
    private static extern bool DeactivateActCtx(uint flags, IntPtr cookie);
    [DllImport("kernel32.dll")]
    private static extern void ReleaseActCtx(IntPtr context);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern IntPtr LoadLibraryEx(string name, IntPtr file, uint flags);
    [DllImport("kernel32.dll", CharSet = CharSet.Ansi, ExactSpelling = true)]
    private static extern IntPtr GetProcAddress(IntPtr module, string symbol);
    [DllImport("kernel32.dll", ExactSpelling = true)]
    private static extern bool FreeLibrary(IntPtr module);

    public static void Check(string path) {
        // Resolve side-by-side libraries using the executable's manifest, not PowerShell's.
        var spec = new ActCtx { size = (uint)Marshal.SizeOf<ActCtx>(), flags = 8,
            source = path, resource = new IntPtr(1) };
        IntPtr context = CreateActCtx(ref spec);
        if (context == new IntPtr(-1)) {
            Console.WriteLine("CreateActCtx failed: " + Marshal.GetLastWin32Error());
            Inspect(path);
            return;
        }
        try {
            if (!ActivateActCtx(context, out IntPtr cookie))
                throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
            try { Inspect(path); }
            finally { DeactivateActCtx(0, cookie); }
        } finally { ReleaseActCtx(context); }
    }

    private static void Inspect(string path) {
        byte[] data = File.ReadAllBytes(path);
        int pe = ReadInt(data, 0x3C);
        int optional = pe + 24;
        bool wide = BitConverter.ToUInt16(data, optional) == 0x20B;
        int directories = optional + (wide ? 112 : 96);
        int imports = ReadInt(data, directories + 8);
        int sectionCount = BitConverter.ToUInt16(data, pe + 6);
        int firstSection = optional + BitConverter.ToUInt16(data, pe + 20);
        int unresolved = 0;
        for (int i = Offset(data, imports, firstSection, sectionCount); ReadInt(data, i + 12) != 0; i += 20) {
            string library = Name(data, Offset(data, ReadInt(data, i + 12), firstSection, sectionCount));
            IntPtr module = LoadLibraryEx(library, IntPtr.Zero, 0x800);
            if (module == IntPtr.Zero) {
                Console.WriteLine(library + ": " + Marshal.GetLastWin32Error());
                unresolved++;
                continue;
            }
            int thunks = ReadInt(data, i);
            if (thunks == 0) thunks = ReadInt(data, i + 16);
            int size = wide ? 8 : 4;
            for (int entry = Offset(data, thunks, firstSection, sectionCount); ; entry += size) {
                long address = wide ? BitConverter.ToInt64(data, entry) : ReadInt(data, entry);
                if (address == 0) break;
                if (address < 0) continue;
                string symbol = Name(data, Offset(data, (int)address, firstSection, sectionCount) + 2);
                if (GetProcAddress(module, symbol) == IntPtr.Zero) {
                    Console.WriteLine(library + "!" + symbol + ": missing");
                    unresolved++;
                }
            }
            FreeLibrary(module);
        }
        Console.WriteLine("Unresolved named Windows imports: " + unresolved);
    }

    private static int ReadInt(byte[] data, int offset) { return BitConverter.ToInt32(data, offset); }

    private static int Offset(byte[] data, int rva, int sections, int count) {
        for (int index = 0; index < count; index++) {
            int section = sections + index * 40;
            int virtualAddress = ReadInt(data, section + 12);
            int rawSize = ReadInt(data, section + 16);
            if (rva >= virtualAddress && rva < virtualAddress + rawSize) {
                return ReadInt(data, section + 20) + rva - virtualAddress;
            }
        }
        throw new InvalidDataException("Unexpected PE import address: " + rva);
    }

    private static string Name(byte[] data, int offset) {
        int end = Array.IndexOf(data, (byte)0, offset);
        return Encoding.ASCII.GetString(data, offset, end - offset);
    }
}
'@

[WindowsImports]::Check((Resolve-Path -LiteralPath $Executable).Path)
