"""Put files on the Windows clipboard the way Explorer does.

The data is handed to the clipboard as a CF_HDROP list - the format the
shell uses for copied files. The process stays alive, because the clipboard
is owned by the process that wrote it.

Usage:  python tools/clipboard_probe.py <seconds> <file> [file...]
"""
import ctypes
import ctypes.wintypes as wt
import sys
import time

CF_HDROP = 0x000F
GMEM_MOVEABLE = 0x0002


class DROPFILES(ctypes.Structure):
    _fields_ = [
        ("pFiles", wt.DWORD),
        ("pt", wt.POINT),
        ("fNC", wt.BOOL),
        ("fWide", wt.BOOL),
    ]


shell32 = ctypes.WinDLL("shell32", use_last_error=True)
user32 = ctypes.WinDLL("user32", use_last_error=True)
kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)

# Without these the handles are cut to 32 bits and every call lands in the
# wrong place.
kernel32.GlobalAlloc.restype = wt.HGLOBAL
kernel32.GlobalAlloc.argtypes = [wt.UINT, ctypes.c_size_t]
kernel32.GlobalLock.restype = wt.LPVOID
kernel32.GlobalLock.argtypes = [wt.HGLOBAL]
kernel32.GlobalUnlock.argtypes = [wt.HGLOBAL]
user32.SetClipboardData.restype = wt.HANDLE
user32.SetClipboardData.argtypes = [wt.UINT, wt.HANDLE]
user32.GetClipboardData.restype = wt.HANDLE
user32.GetClipboardData.argtypes = [wt.UINT]
shell32.DragQueryFileW.restype = wt.UINT
shell32.DragQueryFileW.argtypes = [wt.HANDLE, wt.UINT, wt.LPWSTR, wt.UINT]


def set_files(paths):
    user32.OpenClipboard.restype = wt.BOOL
    if not user32.OpenClipboard(None):
        raise ctypes.WinError(ctypes.get_last_error())
    try:
        user32.EmptyClipboard()
        raw = b""
        for path in paths:
            raw += path.encode("utf-16-le") + b"\x00\x00"
        raw += b"\x00\x00"
        header = ctypes.sizeof(DROPFILES)
        handle = kernel32.GlobalAlloc(GMEM_MOVEABLE, header + len(raw))
        base = kernel32.GlobalLock(handle)
        ctypes.memmove(base, raw, len(raw))
        df = DROPFILES()
        df.pFiles = header
        df.fWide = True
        ctypes.memmove(base, ctypes.addressof(df), header)
        kernel32.GlobalUnlock(handle)
        user32.SetClipboardData(CF_HDROP, handle)
    finally:
        user32.CloseClipboard()


def main():
    seconds = float(sys.argv[1])
    paths = sys.argv[2:]
    set_files(paths)
    print("clipboard:", ", ".join(paths), flush=True)
    time.sleep(seconds)


if __name__ == "__main__":
    main()
