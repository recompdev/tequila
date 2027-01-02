# reads MSI Afterburner's shared memory once: name, value, unit
import ctypes, struct
from ctypes import wintypes as w
k=ctypes.WinDLL('kernel32',use_last_error=True); k.OpenFileMappingW.restype=w.HANDLE; k.MapViewOfFile.restype=ctypes.c_void_p; k.MapViewOfFile.argtypes=[w.HANDLE,w.DWORD,w.DWORD,w.DWORD,ctypes.c_size_t]
def read():
    h=k.OpenFileMappingW(4,False,'MAHMSharedMemory')
    if not h: return None
    p=k.MapViewOfFile(h,4,0,0,0); sig,ver,hs,n,es=struct.unpack('<5I',ctypes.string_at(p,20)); out={}
    for i in range(n):
        b=ctypes.string_at(p+hs+i*es,1324); s=lambda o:b[o:o+260].split(b'\0')[0].decode('latin1')
        out[s(0)]=(round(struct.unpack_from('<f',b,1300)[0],1),s(260))
    k.UnmapViewOfFile(ctypes.c_void_p(p)); k.CloseHandle(h); return out
COLS=['GPU temperature','GPU usage','FB usage','BUS usage','Core clock','Power','GPU voltage','CPU temperature','CPU usage','CPU clock','CPU power','RAM usage','Commit charge','Framerate','Frametime']
def start(path):
    # one line a second while the run lasts; returns the event that ends it, None without Afterburner
    import threading, time
    if read() is None: return None
    stop=threading.Event()
    def go():
        with open(path,'w',encoding='utf-8') as f:
            f.write('time,'+','.join(COLS)+'\n')
            while not stop.wait(1):
                r=read() or {}; f.write(f'{time.time():.1f},'+','.join(str(r.get(c,('',))[0]) for c in COLS)+'\n'); f.flush()
    threading.Thread(target=go,daemon=True).start(); return stop
if __name__=='__main__':
    r=read(); print('no access' if r is None else '\n'.join(f'{a}: {v} {u}' for a,(v,u) in r.items()))
