"""Validate LumaDeck 0.2.20 on a randomly named inactive Win32 desktop.
No desktop switch, real user input, clipboard access or screenshots.
Pass --ai-panel-only after the exe path to exercise the WPF page in an isolated profile.
Pass --close-only after the exe path to run the window-close checks separately."""
from ctypes import *
from ctypes.wintypes import *
from pathlib import Path
import os, secrets, shutil, time, sys, tempfile, tomllib, threading, queue
from contextlib import contextmanager
from hashlib import sha256

class SI(Structure):
    _fields_ = [('cb',DWORD),('lpReserved',LPWSTR),('lpDesktop',LPWSTR),('lpTitle',LPWSTR)] + [(n,DWORD) for n in ('x','y','sx','sy','cx','cy','fill','flags')]+[('show',WORD),('res',WORD),('res2',LPVOID),('stdin',HANDLE),('stdout',HANDLE),('stderr',HANDLE)]
class PI(Structure):
    _fields_ = [('proc', HANDLE),('thread',HANDLE),('pid',DWORD),('tid',DWORD)]

user=WinDLL('user32',use_last_error=True)
kernel=WinDLL('kernel32',use_last_error=True)
def api(lib,name,ret,*args):
    func=getattr(lib,name)
    func.argtypes=args
    func.restype=ret
    return func
EnumProc=WINFUNCTYPE(BOOL,HWND,LPARAM)
create=api(user,'CreateDesktopW',HANDLE,LPCWSTR,LPVOID,LPVOID,DWORD,DWORD,LPVOID)
close=api(user,'CloseDesktop',BOOL,HANDLE)
enum=api(user,'EnumDesktopWindows',BOOL,HANDLE,EnumProc,LPARAM)
getpid=api(user,'GetWindowThreadProcessId',DWORD,HWND,POINTER(DWORD))
getclass=api(user,'GetClassNameW',c_int,HWND,LPWSTR,c_int)
isvisible=api(user,'IsWindowVisible',BOOL,HWND)
getrect=api(user,'GetWindowRect',BOOL,HWND,POINTER(RECT))
send=api(user,'PostMessageW',BOOL,HWND,UINT,WPARAM,LPARAM)
spawn=api(kernel,'CreateProcessW',BOOL,LPCWSTR,LPWSTR,LPVOID,LPVOID,BOOL,DWORD,LPVOID,LPCWSTR,POINTER(SI),POINTER(PI))
wait=api(kernel,'WaitForSingleObject',DWORD,HANDLE,DWORD)
end=api(kernel,'TerminateProcess',BOOL,HANDLE,UINT)
exitcode=api(kernel,'GetExitCodeProcess',BOOL,HANDLE,POINTER(DWORD))
release=api(kernel,'CloseHandle',BOOL,HANDLE)
base=Path(__file__).resolve().parent
if not __debug__:
    raise RuntimeError("Run without -O so assertions are active")
source = Path(sys.argv[1]).resolve(strict=True) if len(sys.argv) > 1 else base.parent/'Installer/payload/LumaDeck.exe'
folder=Path(tempfile.mkdtemp(prefix='LumaDeck-test-'))
exe=folder/'LumaDeck.exe'
shutil.copy2(source,exe)
shutil.copy2(source.parent/'LumaDeck.install',folder/'LumaDeck.install')
assert (folder/'LumaDeck.install').read_text('utf8').strip()=='LumaDeck per-user v1'
assert not (folder/'LumaGuard.exe').exists()
shutil.copytree(source.parent/'Island',folder/'Island')
cfg=folder/'LumaDeck.data/config.toml'
name='LumaDeckPrivate'+secrets.token_hex(12)
desk=create(name,None,None,0,0x1ff,None)
if not desk: raise WinError(get_last_error())
pi=PI()
si=SI()
si.cb=sizeof(si)
si.lpDesktop=name
si.flags=1
si.show=0
logpath=folder/'observed.log'
def log(*msg):
    with logpath.open('a',encoding='utf8') as out:
        print(*msg,file=out)
    print(*msg,flush=True)
dpi=api(user,'SetProcessDpiAwarenessContext',BOOL,HANDLE)
dpi(HANDLE(-4))
windowDpi=api(user,'GetDpiForWindow',UINT,HWND)
gettext=api(user,'GetWindowTextW',c_int,HWND,LPWSTR,c_int)
register=api(user,'RegisterWindowMessageW',UINT,LPCWSTR)
reg=getattr(user,'GetWindowRgn')
reg.argtypes=[HWND,HANDLE]
reg.restype=c_int
gdi=WinDLL('gdi32')
rgn=api(gdi,'CreateRectRgn',HANDLE,c_int,c_int,c_int,c_int)
point=api(gdi,'PtInRegion',BOOL,HANDLE,c_int,c_int)
freergn=api(gdi,'DeleteObject',BOOL,HANDLE)
getsys=api(user,'GetSystemMetrics',c_int,c_int)
def xy(r):return (r.left,r.top,r.right,r.bottom)
def rect(w):
    r=RECT()
    assert getrect(w,byref(r))
    return xy(r)
def own():
    items={}
    @EnumProc
    def seen(w,l):
        pid=DWORD()
        getpid(w,byref(pid))
        if pid.value==pi.pid:
            cls=create_unicode_buffer(256)
            title=create_unicode_buffer(256)
            getclass(w,cls,len(cls))
            key=cls.value
            if key=='LumaDeck':
                key='input' if gettext(w,title,len(title)) else 'surface'
            items[key]=w
        return 1
    enum(desk,seen,0)
    return items
def shown():
    return {k:rect(w) for k,w in own().items() if k in ['surface','input'] and isvisible(w)}
def run(args,main=False,fixture=False,codex_home=None,chat_fixture=False):
    p=pi if main else PI()
    cmd='"'+str(exe)+'"'+(' '+args if args else '')
    # The fixture flag belongs only to the private UI runs, including snap restart.
    # Keep the parent, --quit commands and migration run free of this flag.
    env=dict(os.environ)
    env.pop('LUMADECK_IMMERSION_FIXTURE',None)
    env.pop('LUMADECK_CHAT_FIXTURE',None)
    if chat_fixture:
        assert fixture and main and not args and codex_home is None
        env['LUMADECK_CHAT_FIXTURE']='1'
    if fixture:
        assert main and not args
        env['LUMADECK_IMMERSION_FIXTURE']='1'
    if codex_home is not None:
        env['CODEX_HOME']=str(codex_home)
    block=create_unicode_buffer(''.join(f'{k}={v}\0' for k,v in sorted(env.items(),key=lambda kv:kv[0].upper())))
    if not spawn(str(exe),create_unicode_buffer(cmd),None,None,False,0x400,block,str(folder),byref(si),byref(p)):raise WinError(get_last_error())
    release(p.thread)
    if main:return
    try:
        if wait(p.proc,10000)!=0:
            end(p.proc,1)
            raise RuntimeError('child timed out')
        code=DWORD()
        assert exitcode(p.proc,byref(code))
        return code.value
    finally:release(p.proc)
def stopped():
    assert wait(pi.proc,5000)==0
    code=DWORD()
    assert exitcode(pi.proc,byref(code)) and code.value==0
    assert not own()

# All physical positions below use screen coordinates. Region data and injected
# mouse messages alone use coordinates relative to the current input window.
getdata=api(gdi,'GetRegionData',DWORD,HANDLE,DWORD,LPVOID)
# Installed Dock menu: six 34 DIP rows, two 9 DIP dividers and 7 DIP at each end.
rows={'settings':24, 'launcher':58, 'home':92, 'manager':126, 'immersion':169, 'quit':212}
mid=(getsys(0)//2,getsys(1)//2)

def post(w,msg,wp,lp,key='input'):
    pid=DWORD()
    if not w or own().get(key)!=w or not getpid(w,byref(pid)) or pid.value!=pi.pid or wait(pi.proc,0)!=258:
        raise RuntimeError('target is no longer our test window')
    if not send(w,msg,wp,lp):
        raise WinError(get_last_error())

def config_mode():
    try:
        return tomllib.loads(cfg.read_text('utf8'))['general']['fusion']
    except (OSError, KeyError, tomllib.TOMLDecodeError):
        return None

class Shape:
    def __init__(self,w):
        self.w=w
        self.k=windowDpi(w)/96
        self.x,self.y,self.right,self.bottom=rect(w)
        self.bands=[]
        self.boxes=[]
        self.corner=[]
        self.center=False
        self.input_visible=bool(isvisible(w))
        clip=rgn(0,0,0,0)
        if not clip:
            raise WinError(get_last_error())
        try:
            self.region=reg(w,clip)
            if self.region<2:
                return
            length=getdata(clip,0,None)
            if not 32<=length<=4_000_000:
                raise RuntimeError(('region size',length))
            buf=create_string_buffer(length)
            assert getdata(clip,length,buf)==length
            offset,_,n,_=(DWORD*4).from_buffer_copy(buf)
            assert offset+n*sizeof(RECT)<=length
            # Win32 provides non-overlapping rectangles ordered top to bottom.
            for i in range(n):
                x,y,r,b=xy(RECT.from_buffer_copy(buf,offset+i*sizeof(RECT)))
                x,r=x+self.x,r+self.x
                y,b=y+self.y,b+self.y
                # The optional 7-DIP desktop zone is separate from all three
                # capsules and never part of the two-pixel reveal edge.
                if r==getsys(0) and abs(r-x-7*self.k)<=1 and y>mid[1]:
                    self.corner.append((x,y,r,b))
                    continue
                self.boxes.append((x,y,r,b))
                if self.bands and self.bands[-1][3]>=y:
                    l,t,h,z=self.bands[-1]
                    self.bands[-1]=(min(l,x),t,max(h,r),max(z,b))
                else:
                    self.bands.append((x,y,r,b))
            self.center=bool(point(clip,mid[0]-self.x,mid[1]-self.y))
        finally:
            freergn(clip)

    def click(self,x,y,right=False,*,middle=False):
        if rect(self.w)[:2]!=(self.x,self.y):
            raise RuntimeError('input moved while targeting')
        x,y=x-self.x,y-self.y
        clip=rgn(0,0,0,0)
        try:
            assert reg(self.w,clip)>=2 and point(clip,x,y),('outside input',x,y)
        finally:
            freergn(clip)
        lp=(x&65535)|((y&65535)<<16)
        assert not (right and middle)
        msg,button=(0x207,0x10) if middle else (0x204,2) if right else (0x201,1)
        post(self.w,msg,button,lp)
        post(self.w,msg+1,0,lp)

    def layout(self,mode):
        if self.center or any(not 15*self.k<b-y<100*self.k for x,y,r,b in self.bands):
            return False
        where=['top' if b<mid[1]*0.65 else 'dock' if y>mid[1]*1.35 else '?' for x,y,r,b in self.bands]
        return where=={'top':['top'],'dock':['dock'],'merged':['dock'],'split':['top','dock']}[mode]

    def menu(self,upper,probe):
        # The top and bottom controls can coexist with the menu. Identify the
        # menu by its own strip, then measure from the edge away from the bar.
        spans=[(x,r) for x,y,r,b in self.boxes if y<=probe<b and 155*self.k<r-x<396*self.k]
        if len(spans)!=1:
            return None
        x=sum(spans[0])//2
        col=[(y,b) for l,y,r,b in self.boxes if l<=x<r]
        top=bottom=probe
        for y,b in reversed(col):
            if y<=top<=b:
                top=y
        for y,b in col:
            if y<=bottom<=b:
                bottom=b
        if abs(bottom-top-236*self.k)>1:
            return None
        return (x,bottom-round(236*self.k) if upper else top)

def inspect(hidden=False):
    ws=own()
    if not all(key in ws for key in ('LumaDeckHost','input','surface')):
        return None
    if not hidden and not all(isvisible(ws[key]) for key in ('surface','input')):
        return None
    s=Shape(ws['input'])
    s.surface_visible=bool(isvisible(ws['surface']))
    return s if (hidden or s.bands) and s.k else None

def observe(label,check,limit=12,*,hidden=False,stable=.4):
    due=time.monotonic()+limit
    steady=None
    while time.monotonic()<due:
        if wait(pi.proc,0)==0:
            raise RuntimeError('application exited early during '+label)
        try:
            s=inspect(hidden=hidden)
        except AssertionError:
            # Changing layout may replace the HWND during a sample.
            s=None
        if s and check(s):
            if steady is None:
                steady=time.monotonic()
            if time.monotonic()-steady>stable:
                log(label,'dpi',round(s.k*96),'bands',s.bands,'center hit',s.center)
                return s
        else:
            steady=None
        time.sleep(.07)
    if s: log('timeout at', label, s.bands, s.center, s.k, 'input HWND',(s.x,s.y,s.right,s.bottom), 'surface visible',s.surface_visible, 'region',s.region, 'sample',s.boxes[:4],s.boxes[-4:])
    raise RuntimeError('timed out waiting for '+label)

def idle(mode):
    return observe(mode,lambda s:s.layout(mode) and config_mode()==mode and (mode not in ('dock','merged') or not islands()))

def choose(s,target,anchor=None):
    x,y,r,b=s.bands[0]
    upper=b<mid[1]
    cx=(x+r)//2 if upper else r-round(22*s.k)
    probe=b+round(90*s.k) if upper else y-round(90*s.k)
    s.click(*(anchor or (cx,(y+b)//2)),right=True)
    menu=observe('menu -> '+target,lambda z:z.menu(upper,probe))
    left,top=menu.menu(upper,probe)
    menu.click(left,top+round(rows[target]*menu.k))

def expanded(s):
    return any(b-y>135*s.k and r-x>185*s.k for x,y,r,b in s.bands)


def island_frames(include_hidden=False):
    views=[]
    @EnumProc
    def visit(w,_):
        cls=create_unicode_buffer(260)
        getclass(w,cls,len(cls))
        if cls.value.startswith('HwndWrapper[LumaIsland;') and (include_hidden or isvisible(w)):
            p=DWORD()
            getpid(w,byref(p))
            x,y,r,b=rect(w)
            if include_hidden or (r-x>10 and b-y>5): views.append((p.value,w,(x,y,r,b)))
        return 1
    enum(desk,visit,0)
    return views

def islands():
    return [(pid,bounds) for pid,w,bounds in island_frames()]

# Only the new worker thread binds to our inactive desktop. No input desktop
# switches, appbars, work-area writes, global input, or foreign HWND messages.
set_thread_desktop=api(user,'SetThreadDesktop',BOOL,HANDLE)
thread_desktop=api(user,'GetThreadDesktop',HANDLE,DWORD)
thread_id=api(kernel,'GetCurrentThreadId',DWORD)
object_info=api(user,'GetUserObjectInformationW',BOOL,HANDLE,c_int,LPVOID,DWORD,POINTER(DWORD))
module=api(kernel,'GetModuleHandleW',HANDLE,LPCWSTR)
class WindowClass(Structure):
    _fields_=[('style',UINT),('proc',LPVOID),('cls_extra',c_int),('wnd_extra',c_int),
              ('instance',HANDLE),('icon',HANDLE),('cursor',HANDLE),('background',HANDLE),
              ('menu',LPCWSTR),('name',LPCWSTR)]
register_class=api(user,'RegisterClassW',WORD,POINTER(WindowClass))
unregister_class=api(user,'UnregisterClassW',BOOL,LPCWSTR,HANDLE)
new_window=api(user,'CreateWindowExW',HWND,DWORD,LPCWSTR,LPCWSTR,DWORD,c_int,c_int,c_int,c_int,HWND,HANDLE,HANDLE,LPVOID)
destroy_window=api(user,'DestroyWindow',BOOL,HWND)
show_window=api(user,'ShowWindow',BOOL,HWND,c_int)
zoomed=api(user,'IsZoomed',BOOL,HWND)
set_prop=api(user,'SetPropW',BOOL,HWND,LPCWSTR,HANDLE)
remove_prop=api(user,'RemovePropW',HANDLE,HWND,LPCWSTR)
set_style=api(user,'SetWindowLongW',LONG,HWND,c_int,LONG)
set_position=api(user,'SetWindowPos',BOOL,HWND,HWND,c_int,c_int,c_int,c_int,UINT)
peek_message=api(user,'PeekMessageW',BOOL,POINTER(MSG),HWND,UINT,UINT,UINT)
dispatch=api(user,'DispatchMessageW',c_ssize_t,POINTER(MSG))

class GuiInfo(Structure):
    _fields_=[('size',DWORD),('flags',DWORD),('active',HWND),('focus',HWND),
              ('capture',HWND),('menu',HWND),('move',HWND),('caret',HWND),('caret_box',RECT)]
gui_info=api(user,'GetGUIThreadInfo',BOOL,DWORD,POINTER(GuiInfo))
active_window=api(user,'GetActiveWindow',HWND)
focus_window=api(user,'GetFocus',HWND)

def assert_private_thread():
    tid=thread_id()
    buf=create_unicode_buffer(256)
    need=DWORD()
    if not object_info(thread_desktop(tid),2,buf,sizeof(buf),byref(need)) or buf.value!=name:
        raise RuntimeError('fixture thread is not on the private desktop')

def own_fixture(w):
    pid=DWORD()
    return w and getpid(w,byref(pid))==thread_id() and pid.value==os.getpid()

def fixture_worker(requests,replies,stop):
    w=None
    registered=False
    cls=name+'Fixture'
    instance=module(None)
    normal=0x00CF0000  # WS_OVERLAPPEDWINDOW
    try:
        if not set_thread_desktop(desk):
            raise WinError(get_last_error())
        assert_private_thread()
        wc=WindowClass()
        wc.proc=cast(user.DefWindowProcW,c_void_p).value
        wc.instance=instance
        wc.name=cls
        if not register_class(byref(wc)):
            raise WinError(get_last_error())
        registered=True
        width,height=getsys(0),getsys(1)
        standard=(width//4,height//4,width//2,height//2)
        w=new_window(0x00040000,cls,'LumaDeck private window',normal,*standard,None,None,instance,None)
        if not w:
            raise WinError(get_last_error())
        # Consume any initial SW_HIDE specified by a hidden test runner before
        # asking for the exact fixture state. The thread is already isolated.
        show_window(w,0)
        # Some ctypes versions omit the last reserved DWORD of MSG.
        msg_storage=create_string_buffer(sizeof(MSG)+sizeof(DWORD))
        message=cast(msg_storage,POINTER(MSG))
        last_mode=None
        watch=None
        def private_focus(target):
            # Never use thread zero (the system foreground queue). Both
            # targets belong to this inactive desktop and this test only.
            pid=DWORD()
            tid=getpid(target,byref(pid))
            if not tid or pid.value!=pi.pid or not own_fixture(w):
                raise RuntimeError('private focus target disappeared')
            info=GuiInfo()
            info.size=sizeof(info)
            if not gui_info(tid,byref(info)):
                raise WinError(get_last_error())
            return active_window(),focus_window(),info.active,info.focus
        while not stop.is_set():
            if not own_fixture(w):
                raise RuntimeError('fixture window disappeared')
            while peek_message(message,w,0,0,1):
                dispatch(message)
            if watch is not None:
                sample=private_focus(watch)
                if sample!=baseline and changed is None:
                    changed=sample
                samples+=1
            try:
                mode=requests.get(timeout=.015)
            except queue.Empty:
                continue
            if not own_fixture(w):
                raise RuntimeError('unexpected fixture owner')
            if mode=='focus-start':
                assert watch is None
                watch=own()['input']
                baseline=private_focus(watch)
                changed=None
                samples=0
                replies.put((mode,w,baseline))
                continue
            if mode=='focus-stop':
                assert watch is not None and samples>0
                assert changed is None,('Private focus changed while showing a hint',baseline,changed)
                replies.put((mode,w,(baseline,samples)))
                watch=None
                continue
            assert watch is None
            remove_prop(w,'NonRudeHWND')
            if mode=='appframe':
                if not set_prop(w,'NonRudeHWND',1):
                    raise WinError(get_last_error())
                show_window(w,3)
                set_last_error(0)
                if not set_style(w,-16,LONG(0x15070000)) and get_last_error():
                    raise WinError(get_last_error())
                assert set_position(w,None,0,0,width,height,0x0060)
            elif mode=='maximized':
                if last_mode=='fullscreen':
                    # Restore the caption and resize frame on this same HWND.
                    # Maximizing a WS_POPUP would still look like a game.
                    set_last_error(0)
                    if not set_style(w,-16,LONG(normal|0x10000000)) and get_last_error():
                        raise WinError(get_last_error())
                    assert set_position(w,None,*standard,0x0060)
                show_window(w,3)  # SW_MAXIMIZE, keeping caption and resize frame
            else:
                if zoomed(w):
                    show_window(w,9)  # SW_RESTORE
                full=mode=='fullscreen'
                assert full or mode=='normal'
                style=0x80000000 if full else normal  # WS_POPUP only for fullscreen
                set_last_error(0)
                if not set_style(w,-16,LONG(style|(0x10000000 if isvisible(w) else 0))) and get_last_error():
                    raise WinError(get_last_error())
                bounds=(0,0,width,height) if full else standard
                if not set_position(w,None,*bounds,0x0060):  # FRAMECHANGED | SHOWWINDOW
                    raise WinError(get_last_error())
                show_window(w,5)
            bounds=rect(w)
            assert isvisible(w) and bool(zoomed(w))==(mode in ('maximized','appframe')),(mode,bounds)
            if mode=='fullscreen':
                assert bounds==(0,0,width,height),bounds
            if mode=='normal':
                assert 0<bounds[0]<bounds[2]<width and 0<bounds[1]<bounds[3]<height,bounds
            last_mode=mode
            replies.put((mode,w,bounds))
    except BaseException as error:
        replies.put(error)
    finally:
        if own_fixture(w) and not destroy_window(w):
            replies.put(WinError(get_last_error()))
        if registered and not unregister_class(cls,instance):
            replies.put(WinError(get_last_error()))

@contextmanager
def private_window():
    requests,replies,stop=queue.Queue(),queue.Queue(),threading.Event()
    worker=threading.Thread(target=fixture_worker,args=(requests,replies,stop),daemon=True)
    def show(mode):
        requests.put(mode)
        response=replies.get(timeout=8)
        if isinstance(response,BaseException):
            raise response
        got,w,bounds=response
        assert got==mode
        if mode=='focus-stop':
            log('Chat private focus unchanged','fixture + host active/focus',bounds[0],'samples',bounds[1])
        else:
            log('Private fixture',mode,w,bounds)
        return w
    worker.start()
    try:
        yield show
    finally:
        stop.set()
        worker.join(5)
        if worker.is_alive():
            raise RuntimeError('private window owner failed to exit')
        while not replies.empty():
            failure=replies.get_nowait()
            if isinstance(failure,BaseException):
                raise failure

def hover(s,x,y,leave=False):
    # WM_MOUSEMOVE coordinates are signed client positions. A leave also
    # updates the synthetic pointer in the fixture without moving the cursor.
    wx,wy=rect(s.w)[:2]
    dx,dy=x-wx,y-wy
    assert -32768<=dx<=32767 and -32768<=dy<=32767
    if not leave:
        assert any(l<=x<r and t<=y<b for l,t,r,b in s.boxes)
    post(s.w,0x0200,0,(dx&65535)|((dy&65535)<<16))
    if leave:
        post(s.w,0x02A3,0,0)

@contextmanager
def private_documents(count,unsaved=False,blocked=False):
    """Real top-level windows, all on one isolated worker. Only the fixture can approve a close."""
    cls='TestDocuments'+secrets.token_hex(12)
    default=api(user,'DefWindowProcW',c_ssize_t,HWND,UINT,WPARAM,LPARAM)
    question=api(user,'MessageBoxW',c_int,HWND,LPCWSTR,LPCWSTR,UINT)
    owner=api(user,'GetWindow',HWND,HWND,UINT)
    iconic=api(user,'IsIconic',BOOL,HWND)
    documents,requests,cancels,failures=[],[],[],[]
    ready,stop=threading.Event(),threading.Event()
    instance=module(None)

    @WINFUNCTYPE(c_ssize_t,HWND,UINT,WPARAM,LPARAM)
    def proc(w,msg,wp,lp):
        if msg==0x8000+19 and blocked and w in documents:
            # Only the wizard can decide when it is safe to close again.
            menu=api(user,'GetSystemMenu',HANDLE,HWND,BOOL)(w,False)
            api(user,'EnableMenuItem',UINT,HANDLE,UINT,UINT)(menu,0xf060,0)
            return 0
        if msg==0x10 and w in documents:  # WM_CLOSE
            requests.append((w,bool(iconic(w))))
            if unsaved and not cancels:
                # A real modal prompt rejects the request. The fixture then simulates saving.
                choice=question(w,'Save changes before closing?',cls,3)  # MB_YESNOCANCEL
                if choice!=2:
                    failures.append(AssertionError(('expected IDCANCEL',choice)))
                cancels.append(w)
                return 0
        return default(w,msg,wp,lp)

    def work():
        registered=False
        try:
            if not set_thread_desktop(desk):
                raise WinError(get_last_error())
            assert_private_thread()
            wc=WindowClass()
            wc.proc=cast(proc,c_void_p).value
            wc.instance,wc.name=instance,cls
            if not register_class(byref(wc)):
                raise WinError(get_last_error())
            registered=True
            for i in range(count):
                w=new_window(0x40000,cls,'Test document '+str(i),0x00CF0000,
                             36+16*i,36+16*i,800,500,None,None,instance,None)
                assert own_fixture(w)
                if blocked:
                    menu=api(user,'GetSystemMenu',HANDLE,HWND,BOOL)(w,False)
                    assert menu and api(user,'EnableMenuItem',UINT,HANDLE,UINT,UINT)(menu,0xf060,1)!=0xffffffff
                documents.append(w)
                show_window(w,0)
                show_window(w,7)  # SW_SHOWMINNOACTIVE
                assert iconic(w) and isvisible(w)
            ready.set()
            buf=create_string_buffer(sizeof(MSG)+sizeof(DWORD))
            message=cast(buf,POINTER(MSG))
            while not stop.wait(.008):
                while peek_message(message,None,0,0,1):
                    dispatch(message)
        except BaseException as error:
            failures.append(error)
        finally:
            ready.set()
            for w in documents:
                if own_fixture(w):
                    destroy_window(w)
            if registered and not unregister_class(cls,instance):
                failures.append(WinError(get_last_error()))

    thread=threading.Thread(target=work,daemon=True)
    def windows(dialog=False):
        result=[]
        @EnumProc
        def visit(w,_):
            p=DWORD()
            if getpid(w,byref(p))!=thread.native_id or p.value!=os.getpid() or not isvisible(w):
                return True
            kind=create_unicode_buffer(128)
            getclass(w,kind,len(kind))
            if dialog:
                if kind.value=='#32770' and owner(w,4) in documents:
                    result.append(w)
            elif w in documents and kind.value==cls:
                result.append(w)
            return True
        assert enum(desk,visit,0)
        return result
    def cancel():
        dialogs=windows(True)
        if not dialogs:
            return False
        assert len(dialogs)==1
        # Send only to the modal dialog owned by the private fixture's thread.
        assert send(dialogs[0],0x111,2,0)  # WM_COMMAND, IDCANCEL
        return True
    thread.start()
    try:
        assert ready.wait(6)
        if failures: raise failures[0]
        assert set(windows())==set(documents) and len(documents)==count
        yield windows,requests,cancel,cancels
    finally:
        stop.set()
        for _ in range(30):
            thread.join(.1)
            if not thread.is_alive(): break
            cancel()
        assert not thread.is_alive(),'document worker did not stop'
        if failures: raise failures[0]

def check_close_windows(s,regions):
    def until(label,fn):
        due=time.monotonic()+7
        while time.monotonic()<due:
            if fn():
                log('OK',label)
                return
            time.sleep(.05)
        raise RuntimeError('timed out waiting for '+label)
    def width(z):
        left,right=regions(z)[0][1]
        return right-left
    def last(z):
        spans,y=regions(z)
        return spans[1][1]-round(26*z.k),y
    def dock_at(label,baseline,extra):
        return observe(label,lambda z:z.layout('dock') and abs(width(z)-baseline-extra*42*z.k)<2,8)
    def menu_close(z,many):
        z.click(*last(z),right=True)
        # 7 DIP padding, two separators, four actions plus All Windows for groups.
        height=14+2*9+34*(5 if many else 4)
        panel=observe('group close menu' if many else 'single close menu',
                      lambda p:len(p.bands)==2 and abs((p.bands[0][3]-p.bands[0][1])/p.k-height)<3,6)
        l,t,r,b=panel.bands[0]
        panel.click((l+r)//2,b-round(24*panel.k))
    def leave():
        hover(inspect(),0,0,True)
    def settings():
        visible=[]
        for pid,w,_ in island_frames():
            title=create_unicode_buffer(128)
            gettext(w,title,len(title))
            if title.value=='LumaDeck 设置': visible.append((pid,w))
        return visible
    # An unrelated live app supplies a control HWND. The test copy has no guard.
    choose(s,'immersion')
    s=observe('pause fixture immersion before window tests',
              lambda z:z.layout('dock') and (cfg.parent/'immersion-status.txt').read_text('utf8').strip()=='paused')
    assert run('')==0
    s=dock_at('unrelated settings window',width(s),1)
    guard=settings()
    assert len(guard)==1
    base=width(s)

    with private_documents(1,unsaved=True) as (windows,requests,cancel,cancels):
        w=windows()[0]
        menu_close(dock_at('one minimized document',base,1),False)
        until('unsaved document received its normal save prompt',cancel)
        until('cancel preserves the same document',lambda:cancels==[w] and windows()==[w])
        assert requests==[(w,True)],requests
        leave()
        menu_close(dock_at('same document still listed after cancel',base,1),False)
        until('single close accepted after simulated save',lambda:not windows())
        assert [x[0] for x in requests]==[w,w] and settings()==guard
    leave()
    dock_at('only guard remains',base,0)

    enabled=api(user,'IsWindowEnabled',BOOL,HWND)
    iconic=api(user,'IsIconic',BOOL,HWND)
    # Keep a real #32770 save prompt open on the inactive desktop. A
    # second close must surface the prompt without clicking any of its buttons.
    with private_documents(1,unsaved=True) as (windows,requests,cancel,cancels):
        w=windows()[0]
        menu_close(dock_at('modal owner initially minimized',base,1),False)
        until('modal is blocking its owner',lambda:len(windows(True))==1 and not enabled(w))
        modal=windows(True)[0]
        leave()
        z=dock_at('disabled owner is represented once',base,1)
        z.click(*last(z))
        until('click on icon restores the waiting dialog',lambda: not iconic(w) and not iconic(modal) and enabled(modal))
        # GetGUIThreadInfo must run on the fixture desktop. The caller
        # that drives the suite is deliberately on a different desktop.
        def modal_active():
            result=queue.Queue()
            def read_focus():
                try:
                    if not set_thread_desktop(desk):raise WinError(get_last_error())
                    assert_private_thread()
                    info=GuiInfo()
                    info.size=sizeof(info)
                    pid=DWORD()
                    tid=getpid(modal,byref(pid))
                    assert tid and pid.value==os.getpid()
                    if not gui_info(tid,byref(info)):raise WinError(get_last_error())
                    result.put(info.active)
                except BaseException as error:
                    result.put(error)
            reader=threading.Thread(target=read_focus,daemon=True)
            reader.start()
            active=result.get(timeout=2)
            reader.join(1)
            if isinstance(active,BaseException): raise active
            return active==modal
        until('active window is the prompt, not disabled owner',modal_active)
        assert windows(True)==[modal] and requests==[(w,True)] and not cancels
        leave()
        menu_close(dock_at('modal parent close requested',base,1),False)
        time.sleep(.6)
        assert windows(True)==[modal] and requests==[(w,True)] and not cancels and not enabled(w)
        assert cancel()
        until('only fixture cancels prompt',lambda:cancels==[w] and enabled(w))
        leave()
        menu_close(dock_at('unblocked document',base,1),False)
        until('parent closable after prompt',lambda:not windows())
        assert [x[0] for x in requests]==[w,w] and settings()==guard
    leave()
    dock_at('prompt and owner both removed',base,0)

    # A disabled close on a busy setup wizard must survive both menu and
    # preview requests. Only the fixture can enable its close command.
    with private_documents(1,blocked=True) as (windows,requests,_,_):
        w=windows()[0]
        menu_close(dock_at('setup with disabled system close',base,1),False)
        until('disabled close brings wizard forward',lambda: not iconic(w))
        time.sleep(.55)
        assert windows()==[w] and not requests and settings()==guard
        leave()
        z=dock_at('disabled wizard remains accessible',base,1)
        hover(z,*last(z))
        p=observe('wizard preview',lambda a:len(a.bands)==2 and a.bands[0][3]-a.bands[0][1]>75*a.k,6)
        l,t,r,b=p.bands[0]
        x,y=r-round(16*p.k),t+round(16*p.k)
        hover(p,x,y)
        time.sleep(.25)
        p.click(x,y)
        time.sleep(.65)
        assert windows()==[w] and not requests and settings()==guard
        leave()
        assert w in windows() and send(w,0x8000+19,0,0)
        menu_close(dock_at('wizard re-enables closing',base,1),False)
        until('wizard accepts one close when enabled',lambda:not windows())
        assert requests==[(w,False)],requests
        leave()
    dock_at('wizard closed after enabling',base,0)
    # A second wizard finishes on its own after refusing a user close.
    with private_documents(1,blocked=True) as (windows,requests,_,_):
        w=windows()[0]
        menu_close(dock_at('independently finishing wizard',base,1),False)
        until('finish pending on recovered wizard',lambda: not iconic(w))
        time.sleep(.55)
        assert not requests and windows()==[w]
        leave()
    dock_at('wizard released by fixture only',base,0)
    log('PASS: blocking modal, icon restore, disabled close, wizard preview and independent exit')

    for middle in (False,True):
        with private_documents(2) as (windows,requests,_,_):
            z=dock_at('two documents grouped under one new icon',base,1)
            hover(z,*last(z))
            panel=observe('two preview cards',
                          lambda p:len(p.bands)==2 and (p.bands[0][2]-p.bands[0][0])>320*p.k,6)
            l,t,r,b=panel.bands[0]
            first,second=windows()  # EnumDesktopWindows and the card list both use front-to-back order.
            target=first if middle else second
            other=second if middle else first
            x,y=((3*l+r)//4 if middle else (l+3*r)//4),(t+b)//2
            hover(panel,x,y)
            if not middle:
                x,y=r-round(16*panel.k),t+round(16*panel.k)
                hover(panel,x,y)
                panel=observe('hover close button preserves preview bounds',
                              lambda p:len(p.bands)==2 and p.bands[0]==(l,t,r,b),4,stable=.22)
            panel.click(x,y,middle=middle)
            until(('middle click' if middle else 'hover close')+' closes only the intended card',
                  lambda:windows()==[other])
            assert requests==[(target,True)] and settings()==guard,requests
            leave()
        dock_at('preview group removed',base,0)

    with private_documents(2) as (windows,requests,_,_):
        expected=set(windows())
        menu_close(dock_at('two minimized documents for close all',base,1),True)
        until('close all sends a normal close to each document',lambda:not windows())
        assert len(requests)==2 and set(requests)=={(w,True) for w in expected},requests
        assert settings()==guard
    leave()
    dock_at('unrelated settings window survived all close actions',base,0)
    assert run('--quit')==0
    stopped()
    until('private island stopped',lambda:not islands())
    assert not (cfg.parent/'Island/crash.log').exists()
    log('PASS: single close, cancellation in a real modal prompt, preview X and middle close, group close, unrelated window intact')

def check_immersion(s):
    dock_bottom=s.bands[-1][3]
    # Keep the actual status edge as a reference after the Dock withdraws.
    _,status_right,_=capsules(s)
    hint_gap=6
    def phase(expected):
        try:
            return (cfg.parent/'immersion-status.txt').read_text('utf8').strip()==expected
        except OSError:
            return False
    def dock(z):
        return z.layout('dock') and config_mode()=='split' and len(islands())==1
    gap=0
    def set_gap(old,new):
        nonlocal gap
        text=cfg.read_text('utf8')
        for key in ('island_gap','distance'):
            needle=f'{key} = {old}.0'
            assert needle in text
            text=text.replace(needle,f'{key} = {new}.0',1)
        cfg.write_text(text,'utf8')
        gap=new
    def aligned(z,label):
        spans,_=capsule_regions(z,'split',label)
        actual_gap=dock_bottom-z.bands[-1][3]
        log('Lower margin',label,'gap DIP',gap,'gap px',actual_gap)
        assert abs(actual_gap-gap*z.k)<=1,('Unexpected lower margin',label,actual_gap,gap*z.k)
        return centers(spans)
    def full_edge(z):
        width=getsys(0)
        for y in (dock_bottom-2,dock_bottom-1):
            spans=[(x,min(r,width)) for x,t,r,b in z.boxes if t<=y<b and x<width]
            if spans!=[(0,width)]:
                return False
        return True
    def recall(z):
        # A hidden drawing window rules out a painted handle even if it has
        # no mouse target. Only the transparent input HWND should remain.
        if not z or not z.input_visible or z.surface_visible or z.region<2 or not z.boxes or z.center:
            return None
        width=getsys(0)
        top=dock_bottom-2
        if (z.x,z.y,z.right,z.bottom)!=(0,top,width,dock_bottom):
            return None
        # Win32 round-rectangle regions can extend one coordinate beyond the
        # right/bottom HWND bounds. Clip those edges and reject every region
        # above the two physical rows, including the old centered target.
        if any(x<0 or t<top or r>width+1 or b>dock_bottom+1 for x,t,r,b in z.boxes):
            return None
        if not full_edge(z):
            return None
        return (width//4,dock_bottom-1),(width//2,dock_bottom-1)
    def edge(z):
        # The edge no longer changes size with margins. Wait for the live
        # settings update on the same private host before probing either gap.
        return recall(z) is not None and phase('active') and len(islands())==1 and pos(gap)
    def blocked(z):
        # A valid empty region (NULLREGION), or explicitly hidden input.
        # A failed GetWindowRgn call or a missing process is never a pass.
        if not phase('active') or (z.input_visible and not (z.region==1 and not z.boxes)):
            return False
        # Require an actual Hide on the original WPF window, not a crashed
        # companion or a newly created invisible helper with the same class.
        return (not islands() and
                any((pid,w)==original and not isvisible(w) for pid,w,_ in island_frames(include_hidden=True)))
    def restored(z):
        if not phase('active') or not dock(z):
            return False
        return [(pid,w) for pid,w,_ in island_frames()]==[original]
    def away():
        z=inspect(hidden=True)
        assert z and z.input_visible
        hover(z,*mid,leave=True)
    def wait_edge(label):
        z=observe(label,edge,12,hidden=True)
        rail,center=recall(z)
        log('Full-width edge only (physical px)',z.right-z.x,'x',z.bottom-z.y,
            'gap DIP',gap,'quarter point',rail,'center point',center,
            'no raised center target, drawing surface hidden')
        return z
    # The host consumes these ASCII commands only with BOTH private flags,
    # a matching inactive desktop, and our still-live fixture HWND.
    command=cfg.parent/'chat-fixture.txt'
    receipt=cfg.parent/'chat-click.txt'
    def require_fixture():
        found=[]
        @EnumProc
        def locate(w,_):
            if w==handle:
                pid=DWORD()
                if getpid(w,byref(pid)) and pid.value==os.getpid() and isvisible(w):
                    found.append(w)
            return 1
        enum(desk,locate,0)
        assert found==[handle] and wait(pi.proc,0)==258,'private fixture is not available'
    def chat(action):
        assert action in ('wechat','qq','native-on','native-off','clear')
        require_fixture()
        assert not command.exists() and not receipt.exists(),('Stale fixture output',action)
        pending=command.with_suffix('.pending')
        pending.write_bytes(action.encode('ascii'))
        began=time.monotonic()
        pending.rename(command)
        while command.exists():
            if time.monotonic()-began>5:
                raise RuntimeError('Private chat command was not consumed: '+action)
            time.sleep(.025)
        log('Chat fixture consumed',action)
        return began
    def flash():
        # Only this private taskbar listener receives a synthetic HSHELL_FLASH.
        # The target HWND is our own fixture, never a real application.
        require_fixture()
        hook=register('SHELLHOOK')
        assert hook and not receipt.exists()
        post(own()['LumaDeckHost'],hook,0x8006,handle,'LumaDeckHost')
    def hint_size(z):
        # One isolated rounded rectangle plus the exact two physical edge
        # rows. The fixture reserves 64 DIP below the usable screen baseline.
        if (not z.input_visible or not z.surface_visible or z.center or len(z.bands)!=2 or
                z.region<2 or not full_edge(z) or not phase('active') or len(islands())!=1):
            return None
        x,y,r,b=z.bands[0]
        left,top,right,bottom=z.bands[1]
        screen=getsys(0)
        if (z.x,z.y,z.right,z.bottom)!=(0,y,screen,dock_bottom):
            return None
        if (left,top)!=(0,dock_bottom-2) or not screen<=right<=screen+1 or not dock_bottom<=bottom<=dock_bottom+1:
            return None
        # Allow a single physical pixel for rounding at fractional DPI.
        if max(abs(status_right-r),abs(dock_bottom-b-hint_gap*z.k),abs(b-y-40*z.k))>1:
            return None
        return next((width for width in (144,40,77,200,114,270) if abs(r-x-width*z.k)<=1),None)
    def hint(label,widths,limit=6,*,direct=False):
        def matches(v):
            width=hint_size(v)
            if direct and width==144:
                raise AssertionError('Second message expanded instead of showing two icons')
            return width in widths
        z=observe('Chat hint '+label,matches,limit,stable=.12)
        x,y,r,b=z.bands[0]
        log('Chat hint geometry',label,'DIP',round((r-x)/z.k,2),round((b-y)/z.k,2),
            'right/bottom DIP',round((getsys(0)-r)/z.k,2),round((dock_bottom-b)/z.k,2),
            'status right delta px',r-status_right,
            'full-width 2 px edge retained')
        return z
    def click_chat(z,app):
        # Never click an app, the taskbar or an unknown surface. The host
        # must acknowledge the preceding command on this private desktop.
        require_fixture()
        assert not command.exists() and not receipt.exists()
        width=hint_size(z)
        assert app in ('wechat','qq','flash') and width in (144,40,77,200)
        l,t,r,b=z.bands[0]
        side='single'
        # The rightmost 40 DIP stays clickable across the 3 s collapse.
        x=r-round(20*z.k)
        if width==77:
            side='left' if app=='wechat' else 'right'
            x=l+round(20*z.k) if app=='wechat' else r-round(20*z.k)
        z.click(x,(t+b)//2)
        deadline=time.monotonic()+4
        while True:
            try:
                clicked=receipt.read_text('ascii').strip()
            except (FileNotFoundError,PermissionError):
                clicked=''
            if clicked:
                break
            if time.monotonic()>deadline:
                raise RuntimeError('No simulated chat click receipt for '+app)
            time.sleep(.025)
        assert clicked==app,('Wrong simulated chat target',side,app,clicked)
        receipt.unlink()
        log('Chat simulated click',side,clicked)
    def dock_without_hint(label):
        v=observe('Chat no redundant hint '+label,dock,7,stable=.6)
        aligned(v,label)
        # Ordinary chat hints must not overlap or extend the visible Dock.
        assert abs(v.bands[-1][3]-v.bands[-1][1]-40*v.k)<=1
        assert not receipt.exists()
    def ai(provider,state):
        require_fixture()
        code=run('--ai-event '+provider+' '+state)
        assert code==0,(provider,state,code)
    def ai_above_dock():
        ai('deepseek','completed')
        z=observe('AI above visible Dock',lambda v:len(v.bands)==2 and
                  abs(v.bands[0][2]-v.bands[0][0]-270*v.k)<=1 and v.bands[0][3]<v.bands[1][1],6)
        _,y,r,b=z.bands[0]
        _,right,_=capsules(z)
        # capsule_regions confirms all three bottom islands share this top.
        dy=z.bands[1][1]-b
        log('AI above status','Dock margin DIP',gap,'vertical gap DIP',round(dy/z.k,2),'status right delta px',r-right)
        assert abs(dock_bottom-z.bands[1][3]-gap*z.k)<=1,('Dock shifted during reminder',z.bands)
        assert max(abs(r-right),abs(dy-hint_gap*z.k),abs(b-y-40*z.k))<=1,('AI reminder bounds',z.bands,z.k)
        ai('deepseek','clear')
    def ai_hidden():
        assert fixture('focus-start')==handle
        assert run('--ai-event example completed')==2
        assert run('--ai-event codex invalid')==2
        chat('native-on')
        ai('codex','approval')
        wait_edge('AI defers to a native banner')
        chat('native-off')
        z=hint('AI pending after native banner',(270,))
        x,t,r,b=z.bands[0]
        z.click((x+r)//2,(t+b)//2)
        wait_edge('AI click without a target dismisses only that notice')
        ai('codex','approval')
        wait_edge('AI repeated approval stays dismissed within the dedup window')
        ai('codex','clear')
        for provider in ('codex','antigravity','deepseek','gemini'):
            for state in ('approval','failed','completed'):
                ai(provider,state)
                hint('AI '+provider+' '+state,(270,))
                ai(provider,'clear')
                wait_edge('AI clear '+provider+' '+state)
        ai('codex','approval')
        hint('AI approval expanded',(270,))
        hint('AI approval shrinks after visible time',(40,),12)
        ai('gemini','failed')
        hint('AI failure above existing badge',(270,))
        compact=hint('Two unresolved statuses stay independently clickable',(77,),9)
        x,y,r,b=compact.bands[0]
        compact.click(x+round(20*compact.k),(y+b)//2,right=True)
        hint('Right click clears only the first badge',(40,))
        ai('gemini','completed')
        hint('A newer event replaces the failure badge',(270,))
        observe('Completion expires automatically',edge,8,hidden=True,stable=.3)
        assert fixture('focus-stop')==handle
    def ai_controls():
        # Only the isolated test copy is allowed to write reminder switches.
        require_fixture()
        assert fixture('focus-start')==handle
        assert cfg.parent.resolve()==folder.resolve()/'LumaDeck.data'
        before=cfg.read_bytes()
        switches=cfg.parent/'ai-reminders.json'
        assert not switches.exists()
        def change(disabled,disconnected):
            require_fixture()
            pending=switches.with_suffix('.pending')
            with pending.open('x',encoding='utf8') as stream:
                json.dump(dict(disabled=disabled,disconnected=disconnected),stream)
            pending.replace(switches)
            # Always change the source of a visible approval. Its early
            # removal acknowledges the hot reload without sleeping for it.
            observe('AI controls dismiss newly blocked source',edge,3,hidden=True,stable=.45)
        def suppressed(provider):
            ai(provider,'failed')
            # Do not allow a false pass by waiting out the 5 s notice.
            observe('AI controls suppress '+provider,edge,2,hidden=True,stable=.8)
        ai('codex','approval')
        hint('AI before muting Codex',(270,))
        change(['codex'],['gemini'])
        suppressed('codex')
        suppressed('gemini')
        assert run('--ai-test codex clear')==2
        assert run('--ai-test example completed')==2
        assert run('--ai-test gemini invalid')==2
        for provider,state in [('codex','approval'),('gemini','failed'),('deepseek','completed')]:
            require_fixture()
            assert run('--ai-test '+provider+' '+state)==0
            v=hint('AI preview '+provider+' '+state,(270,),3)
            if provider=='deepseek':
                ai(provider,'clear')
                v=hint('Real clear cannot erase test preview',(270,),2)
            x,y,r,b=v.bands[0]
            v.click((x+r)//2,(y+b)//2)
            observe('AI preview click dismisses without activation',edge,2,hidden=True,stable=.35)
            assert not receipt.exists()
        ai('antigravity','approval')
        hint('AI unaffected source still works',(270,))
        change(['antigravity'],['gemini'])
        ai('codex','approval')
        hint('AI unmuted Codex',(270,))
        change([],['codex'])
        suppressed('codex')
        ai('gemini','approval')
        hint('AI reconnected Gemini',(270,))
        change(['gemini'],[])
        ai('codex','approval')
        hint('AI reconnected Codex',(270,))
        ai('codex','clear')
        observe('AI controls clear final notice',edge,3,hidden=True)
        switches.unlink()
        assert fixture('focus-stop')==handle
        assert cfg.read_bytes()==before,'AI switch edit affected main Dock preferences'
        log('PASS: AI controls hot reload, mute, disconnect, resume, isolated test notices, invalid test rejection, unchanged focus and Dock settings')
    def chat_while_hidden():
        assert fixture('focus-start')==handle
        started=chat('wechat')
        hint('WeChat expanded',(144,),3)
        hint('WeChat compact',(40,))
        elapsed=time.monotonic()-started
        assert 2.5<=elapsed<=5.5,('Unexpected compact delay',elapsed)
        log('Chat single collapse seconds',round(elapsed,3))
        chat('qq')
        pair=hint('immediate pair after QQ',(77,),2.5,direct=True)
        click_chat(pair,'qq')
        single=hint('WeChat remains after selecting QQ on right',(40,))
        # Recall through the very same two rows while a message is pending.
        hover(single,getsys(0)//2,dock_bottom-1)
        dock_without_hint('recalled Dock')
        away()
        single=hint('WeChat returns when Dock withdraws',(40,144))
        click_chat(single,'wechat')
        wait_edge('Chat cleared by both simulated clicks')
        # Reverse arrival and click order. The left icon must still be
        # WeChat. A native notification hides but does not consume QQ.
        chat('qq')
        hint('QQ expanded',(144,),3)
        chat('wechat')
        pair=hint('immediate pair after WeChat',(77,),2.5)
        click_chat(pair,'wechat')
        hint('QQ remains after selecting WeChat on left',(40,144))
        chat('native-on')
        wait_edge('Chat yields to native notification')
        chat('native-off')
        single=hint('QQ restored after native notification',(40,144))
        click_chat(single,'qq')
        wait_edge('Chat empty after QQ click')
        flash()
        hint('taskbar flash expands with app identity',(200,),4)
        flash()
        hint('repeat pulse stays a single compact icon',(40,))
        chat('wechat')
        pair=hint('WeChat plus a flashing task',(77,),3,direct=True)
        chat('native-on')
        wait_edge('Grouped reminder yields to native banner')
        chat('native-off')
        pair=hint('WeChat and task return together',(77,))
        click_chat(pair,'flash')
        single=hint('Only WeChat remains after the flashing task click',(40,))
        click_chat(single,'wechat')
        wait_edge('No reminders after both simulated clicks')
        assert fixture('focus-stop')==handle
    away()
    with private_window() as fixture:
        handle=fixture('normal')
        s=observe('normal window keeps all three capsules',lambda z:phase('active') and dock(z))
        aligned(s,'normal')
        assert fixture('focus-start')==handle
        ai_above_dock()
        chat('clear')
        chat('wechat')
        dock_without_hint('normal Dock')
        chat('clear')
        assert fixture('focus-stop')==handle
        assert fixture('maximized')==handle
        wait_edge('maximized with default flush margins: full-width 2 px edge only')
        ai_hidden()
        ai_controls()
        chat_while_hidden()
        set_gap(0,3)
        wait_edge('maximized with 3 DIP margins: full-width 2 px edge only')
        chat('wechat')
        hint('hidden Dock margin must not move the reminder',(144,40))
        chat('clear')
        strip=wait_edge('3 DIP margin after clearing reminder')
        rail,_=recall(strip)
        hover(strip,*rail)
        time.sleep(.025)
        hover(strip,*mid,leave=True)
        time.sleep(.18)
        strip=inspect(hidden=True)
        assert edge(strip), 'a brief brush across the edge should not open the Dock'
        log('short contact keeps all three capsules hidden')
        rail,_=recall(strip)
        hover(strip,*rail)
        s=observe('private edge hover recalls all three capsules away from the center',dock,7)
        quarter_x=aligned(s,'quarter edge recall')
        away()
        strip=wait_edge('pointer left edge: all three capsules withdraw again')
        _,center=recall(strip)
        hover(strip,*center)
        s=observe('center edge hover recalls all three capsules',dock,7)
        center_x=aligned(s,'center edge recall')
        assert all(abs(a-b)<=1 for a,b in zip(quarter_x,center_x)),('Recall center changed',quarter_x,center_x)
        log('Recall centers independent of pointer (physical px)','group, apps','quarter',quarter_x,'center',center_x)
        away()
        wait_edge('pointer left center: all three capsules withdraw again')
        assert fixture('normal')==handle
        s=observe('restore from maximized returns all three capsules',dock)
        aligned(s,'restored from maximized')
        ai_above_dock()
        s=observe('AI cleared with 3 DIP margin',dock)
        choose(s,'immersion')
        s=observe('disable smart immersion from Dock menu',lambda z:phase('paused') and dock(z))
        away()
        assert fixture('maximized')==handle
        s=observe('disabled: all three capsules stay on maximized window',dock,9,stable=2.5)
        aligned(s,'immersion disabled')
        assert tomllib.loads(cfg.read_text('utf8'))['general']['smart_immersion'] is False
        choose(s,'immersion')
        observe('smart immersion active again',lambda z:phase('active') and z.input_visible,hidden=True)
        away()
        wait_edge('enable smart immersion again while maximized')
        assert fixture('normal')==handle
        s=observe('return to normal before fullscreen',dock)
        away()
        assert fixture('appframe')==handle
        wait_edge('borderless maximized app with NonRudeHWND keeps edge recall')
        set_gap(3,0)
        wait_edge('restoring flush margins keeps the full-width 2 px edge only')
        assert fixture('normal')==handle
        s=observe('return from maximized custom frame',dock)
        aligned(s,'restored from maximized custom frame')
        away()
        live=island_frames()
        assert len(live)==1
        original=live[0][:2]
        log('WPF before fullscreen, PID and HWND',original)
        assert fixture('fullscreen')==handle
        observe('fullscreen: no Rust input and original WPF window hidden',blocked,12,hidden=True,stable=1)
        assert fixture('focus-start')==handle
        chat('wechat')
        def still_blocked(v):
            assert blocked(v) and not v.surface_visible,('Chat leaked into fullscreen',v.bands,v.surface_visible)
            return True
        observe('Chat fullscreen: no hint, no edge and WPF remains hidden',still_blocked,8,hidden=True,stable=1)
        assert fixture('focus-stop')==handle
        assert fixture('maximized')==handle
        single=hint('pending WeChat after fullscreen to maximized',(40,144),10)
        assert [(pid,w) for pid,w,_ in island_frames()]==[original]
        click_chat(single,'wechat')
        wait_edge('Chat fullscreen pending click leaves only edge')
        assert fixture('fullscreen')==handle
        observe('fullscreen again: no Rust input and original WPF hidden',blocked,12,hidden=True,stable=.6)
        ai('antigravity','failed')
        flash()
        observe('AI and taskbar flash stay silent in fullscreen',still_blocked,8,hidden=True,stable=.8)
        assert fixture('maximized')==handle
        hint('AI returns after fullscreen',(270,),8)
        ai('antigravity','clear')
        task=hint('flashing task returns after fullscreen',(200,40),8)
        click_chat(task,'flash')
        wait_edge('Taskbar reminder clicked after fullscreen')
        assert fixture('normal')==handle
        s=observe('restore from fullscreen returns all three capsules and the same WPF window',restored)
        aligned(s,'restored from fullscreen')
    assert not isvisible(handle)
    return observe('fixture disposed on inactive desktop',dock)

try:
    log('Private desktop, no switch. SHA256',sha256(exe.read_bytes()).hexdigest())
    run('',True,fixture=True,chat_fixture=True)
    s=observe('WPF line and only Dock',lambda z:z.layout('dock') and config_mode()=='split' and len(islands())==1,9)
    if '--ai-panel-only' in sys.argv[2:]:
        import json
        fake=cfg.parent/'ai-fixture'
        for rel in ['.codex/thread_history_1.sqlite','.local/bin/agy.exe','AppData/Local/Google/Gemini/app-1.29.3/Gemini.exe']:
            path=fake/rel
            path.parent.mkdir(parents=True,exist_ok=True)
            path.write_text('inert',encoding='utf8')
        (cfg.parent/'ai-reminders.json').write_text('{"disconnected":["gemini"]}',encoding='utf8')
        assert run('') == 0
        def settings_windows():
            result=[]
            for pid,hwnd,box in island_frames():
                title=create_unicode_buffer(128)
                gettext(hwnd,title,len(title))
                if title.value=='LumaDeck 设置': result.append((pid,hwnd))
            return result
        until=time.monotonic()+10
        while not settings_windows() and time.monotonic()<until: time.sleep(.12)
        assert len(settings_windows())==1
        pid,hwnd=settings_windows()[0]
        ps=Path(os.environ['SystemRoot'])/'System32/WindowsPowerShell/v1.0/powershell.exe'
        task=base/'AiReminderChecks'/'Window.ps1'
        cmd=f'"{ps}" -NoProfile -NonInteractive -WindowStyle Hidden -File "{task}" {hwnd} {pid} "{folder}"'
        info=PI()
        if not spawn(str(ps),create_unicode_buffer(cmd),None,None,False,0,None,str(folder),byref(si),byref(info)):raise WinError(get_last_error())
        release(info.thread)
        try:
            assert wait(info.proc,85000)==0
            out=folder/'ai-ui.log'
            if out.exists():log(out.read_text('utf-8-sig'))
            code=DWORD()
            assert exitcode(info.proc,byref(code))
            assert code.value==0,code.value
            assert 'PASS:' in out.read_text('utf-8-sig')
            assert 'LumaDeck.exe' in (fake/'.codex/hooks.json').read_text('utf-8-sig')
            assert not json.loads((fake/'.gemini/config/hooks.json').read_text('utf-8-sig'))
            assert not (cfg.parent/'Island/crash.log').exists()
        finally:release(info.proc)
        raise SystemExit(0)
    top=islands()[0]
    log('WPF PID, frame',top)
    assert top[1][1]==0 and s.bands[-1][3]==getsys(1)-round(64*s.k)
    conf=tomllib.loads(cfg.read_text('utf8'))
    assert conf['general']['smart_immersion'] is True
    assert (cfg.parent/'immersion-status.txt').read_text('utf8').strip()=='active'
    log('Clean install requests smart immersion, with only the isolated fixture active')
    assert conf['general']['classic_island'] and not conf['general']['show_quota']
    assert conf['bar']['distance']==conf['look']['shadows']==0
    assert conf['bar']['several']=='show' and conf['bar']['badges']
    assert not conf['home']['notifications'] and not conf['general']['replace_taskbar']
    def centers(spans):
        # Actual centers of the attached group and of the icon row alone.
        return (spans[0][0]+spans[1][1])/2,sum(spans[1])/2
    # Use the vertical midpoint of the bottom row even when a separate
    # panel or the alternate top capsule also occupies the input region.
    def capsule_regions(z,mode='split',label=None,at_edge=False):
        _,y,_,bottom=z.bands[-1]
        yy=(y+bottom)//2
        boxes=[(x,t,r,b) for x,t,r,b in z.boxes if t<bottom and b>y]
        spans=sorted((x,r) for x,t,r,b in boxes if t<=yy<b)
        assert len(spans)==3,('Expected three independent bottom regions',spans,z.bands)
        (left,controls_end),(app,app_end),(status,right)=spans
        # Measure actual physical centers without rounding odd widths down.
        screen=getsys(0)
        group_x,apps_x=centers(spans)
        # While dragging, neither the cursor nor the preview target can
        # move the app row. Its original bounds are checked by drag_launcher.
        centered_x=apps_x if at_edge else group_x
        dx=centered_x-screen/2
        # Home is part of the launcher width only in Merged.
        attached_offset=(controls_end-left+8*z.k)/2 if mode=='merged' else 24*z.k
        expected_offset=0 if at_edge else attached_offset
        margins=(left,screen-right)
        gaps=((controls_end,app),(app_end,status))
        def bounds_at(x):
            vertical=[(t,b) for l,t,r,b in boxes if l<=x<r]
            return min(t for t,b in vertical),max(b for t,b in vertical)
        extents=[bounds_at((x+r)/2) for x,r in spans]
        # Default icon-only mode has a 5 DIP pad at either end and 42 DIP
        # cells. Count the overflow icon as a cell too.
        slots=round(((app_end-app)/z.k-10)/42)
        if label:
            log('Three separate hit regions',label,spans,'left DIP',round((controls_end-left)/z.k,2),
                'margins px',margins,'gaps px',[r-l for l,r in gaps])
            log('Capsule centers (physical px)',label,'app x',apps_x,'screen x',screen/2,
                'dx',dx,'centers y',[(t+b)/2 for t,b in extents],'heights px',[b-t for t,b in extents],'app cells',slots)
            log('Dynamic center (physical px)',label,'apps only' if at_edge else 'launcher + apps',
                'launcher left',left,'apps right',app_end,'group x',group_x,'apps x',apps_x,
                'screen x',screen/2,'status',spans[2],'app offset DIP',round((apps_x-screen/2)/z.k,3))
        if at_edge is not None:
            assert abs(dx)<=1,('Dock off center',mode,at_edge,dx,spans)
            assert abs(apps_x-screen/2-expected_offset)<=1,('App center offset',mode,apps_x,screen/2,expected_offset)
        assert len(set(extents))==1,('Unequal heights or vertical centers',mode,extents)
        assert slots>=0 and abs(app_end-app-(10+slots*42)*z.k)<=1,('Unexpected application cell width',mode,spans)
        assert abs(margins[1]-8*z.k)<=1,('Status right margin',mode,margins)
        if at_edge is not None:
            distance=left if at_edge else app-controls_end
            assert abs(distance-8*z.k)<=1,('Launcher snap distance',mode,at_edge,distance,spans)
            if label:
                log('Launcher snap geometry',label,'edge' if at_edge else 'apps','distance DIP',round(distance/z.k,2))
        if mode=='merged':
            assert controls_end-left>40*z.k+1,('Missing merged Home on the left',spans)
        else:
            width=controls_end-left
            height=bottom-y
            assert abs(width-40*z.k)<=1 and abs(height-40*z.k)<=1,('Launcher size',mode,width,height)
            # Estimate the fraction of its bounding square occupied by the
            # rounded Win32 region. A square or a wide capsule must fail.
            area=sum((end-x)*(b-t) for x,t,end,b in boxes if left<=x<end<=controls_end)
            coverage=area/(width*height)
            assert .74<=coverage<=.84,('Launcher region is not circular',mode,coverage)
            if label:
                log('Round launcher',label,'DIP',round(width/z.k,2),round(height/z.k,2),'fill',round(coverage,3))
        # Test both gaps over the entire height. No synthetic click is sent
        # into either transparent area or to the window underneath.
        for l,r in gaps:
            assert r-l>6*z.k,('Gap too small',mode,l,r)
            assert not any(x<r and end>l for x,t,end,b in boxes),('Gap intercepts input',mode,l,r)
        if label:
            log('Both gaps pass through',label)
        return spans,yy
    def capsules(z):
        spans,yy=capsule_regions(z)
        status,right=spans[2]
        return status,right,yy
    capsule_regions(s,'split','Split with WPF')
    assert conf['general']['desktop_corner'] and conf['general']['input_status'] and conf['general']['recent_items']
    assert s.corner and abs(sum(b-y for x,y,r,b in s.corner)-32*s.k)<=1,('Desktop corner size',s.corner)
    assert all(x>capsules(s)[1] for x,y,r,b in s.corner)
    log('Separate 7 x 32 DIP desktop corner confirmed outside the status capsule')
    marker=cfg.parent/'shell-action.fixture'
    assert not marker.exists()
    cx,cy,_,_=s.corner[0]
    s.click(cx+1,cy+1)
    s=observe('corner invokes only the mock desktop action',lambda z:z.layout('dock') and marker.exists() and marker.read_text()=='desktop')
    choose(s,'manager')
    s=observe('mock task manager command closes the menu',lambda z:z.layout('dock') and marker.read_text()=='manager')
    # Both the focused reminder run and the full run change the Dock margin.
    ic=folder/'LumaDeck.data/Island/settings.json'
    import json
    def pos(gap):
        try:
            state=json.loads(ic.read_text('utf-8-sig'))
            return state['LineTop']==state['CapsuleTop']==gap
        except (OSError, KeyError, json.JSONDecodeError):
            return False
    if '--ai-only' in sys.argv[2:]:
        check_immersion(s)
        log('PASS: AI reminders, private desktop and immersion')
        sys.exit(0)
    if '--close-only' in sys.argv[2:]:
        check_close_windows(s,capsule_regions)
        sys.exit(0)
    assert conf['general']['launcher_at_edge'] is False
    assert conf['search']['pinned'] and not conf['search']['all_apps']
    def launcher(z,mode='split',at_edge=False):
        # The same 40 DIP launcher ends the Merged Home readout.
        spans,yy=capsule_regions(z,mode,at_edge=at_edge)
        return spans[0][1]-round(20*z.k),yy
    def pinned_panel(z):
        return any(abs((r-x)/z.k-640)<4 and min(abs((b-y)/z.k-h) for h in (188,280,372))<4 for x,y,r,b in z.bands)
    def check_launcher(z,mode='split',at_edge=False,search=False):
        anchor=launcher(z,mode,at_edge)
        z.click(*anchor)
        panel=observe('pinned launcher, no footer ('+mode+')',pinned_panel,7)
        if search:
            # A single WM_CHAR to this private input HWND changes the local
            # search layout. Never send Enter, select a result or type globally.
            post(panel.w,0x0102,ord('s'),1)
            panel=observe('search inside launcher',
                          lambda v:any(abs((r-x)/v.k-800)<4 and b-y>200*v.k for x,y,r,b in v.bands),6)
        assert launcher(panel,mode,at_edge)==anchor,('Launcher moved while open',mode,anchor)
        panel.click(*anchor)
        return observe('close launcher at same anchor ('+mode+')',
                       lambda v:v.layout('dock') and config_mode()==mode and len(islands())==int(mode=='split'),5)
    def check_power(z):
        # No live desktop, global input, shutdown command or real application.
        # The menu handler itself must identify this private fixture before
        # even the first row may be clicked. The fixture writes a receipt in
        # place of dispatching a Windows session action.
        receipt=cfg.parent/'power-fixture.txt'
        assert not receipt.exists() and not (folder/'LumaGuard.exe').exists()
        def state():
            try:return receipt.read_text('utf8')
            except OSError:return ''
        def stage(expected):
            return observe('launcher power '+expected,lambda v:state()==expected,4,stable=.45)
        def open_menu(panel):
            x,y,r,b=next(box for box in panel.bands if abs((box[2]-box[0])/panel.k-640)<4 and box[3]-box[1]>140*panel.k)
            receipt.unlink(missing_ok=True)
            panel.click(r-round(42*panel.k),y+round(42*panel.k))
            opened=observe('power menu on private launcher',lambda v:state() in ('open 0','open 1'),4,stable=.48)
            count=int(state()[-1])
            def pos(height,offset):
                k=opened.k
                # Measure the actual popup edge. A reserved taskbar or keyboard
                # reduces the host work area even on the same display.
                x=r-round(105*k)
                shape=inspect()
                top=min(t for l,t,h,btm in shape.boxes if l<=x<h)
                if top<y:
                    assert abs(top-(y+(12-height)*k))<=2, (top,y,height)
                else:
                    top=y+round(72*k)
                return x,top+round(offset*k)
            return opened,count,pos
        def pick(panel,action):
            menu,count,pos=open_menu(panel)
            assert state()=='open '+str(count)
            offset={'Lock':24,'Sleep':58,'Hibernate':92,'Restart':101+34*count,'ShutDown':135+34*count}[action]
            menu.click(*pos(159+count*34,offset))
            return pos
        # First check return to exactly this launcher on Esc and explicit Cancel.
        anchor=launcher(z)
        z.click(*anchor)
        panel=observe('launcher for power actions',pinned_panel)
        menu,count,pos=open_menu(panel)
        post(menu.w,0x0100,0x1b,1)
        panel=observe('Esc dismisses power menu only',pinned_panel)
        for name in ['ShutDown','Restart']:
            pos=pick(panel,name)
            question=stage('Ask('+name+')')
            if name=='ShutDown':
                question.click(*pos(147,89)) # Cancel, first focusable row
            else:
                post(question.w,0x0100,0x1b,1)
            panel=observe('cancel '+name,lambda v:pinned_panel(v) and state()=='Ask('+name+')')
        for action in ['Restart','ShutDown','Lock','Sleep']+(['Hibernate'] if count else []):
            pos=pick(panel,action)
            if action in ('Restart','ShutDown'):
                question=stage('Ask('+action+')')
                question.click(*pos(147,123))
            z=stage('Execute('+action+')')
            z=observe('simulated '+action+' closes launcher',lambda v:v.layout('dock'))
            if action!=('Hibernate' if count else 'Sleep'):
                z.click(*launcher(z))
                panel=observe('reopen launcher for power',pinned_panel)
        receipt.unlink()
        log('PASS: launcher power, private session substitutes, two distinct confirmation prompts, Esc and cancel, hibernate offered',bool(count))
        return z
    s=check_power(s)
    if '--power-only' in sys.argv[2:]:
        s=check_launcher(s,search=True)
        choose(s,'launcher')
        panel=observe('five-item Dock menu opens launcher',pinned_panel)
        panel.click(*launcher(panel))
        s=observe('back from launcher',lambda z:z.layout('dock'))
        log('PASS: compact Dock menu, launcher and search')
        sys.exit(0)
    s=check_launcher(s,search=True)
    log('Imported start tiles at sample',len(tomllib.loads(cfg.read_text('utf8'))['bar'].get('start_pins',[])))
    def home_rect(z):
        return next(((x,y,r,b) for x,y,r,b in z.bands if abs((r-x)/z.k-456)<3 and (b-y)>200*z.k),None)
    def check_home_menu(z,mode,entry='status'):
        choose(z,'home',launcher(z,mode) if entry=='launcher' else None)
        home=observe('Home from '+mode+' '+entry+' context menu',home_rect,6)
        left,up,right,down=home_rect(home)
        home.click(right-round(36*home.k),up+round(43*home.k))
        return observe('close Home from '+entry,lambda v:v.layout('dock') and config_mode()==mode and len(islands())==int(mode=='split'),5)
    # This private instance alone receives input. Open the same page from both menus.
    for entry in ('launcher', 'status'):
        s=check_home_menu(s,'split',entry)
    def trial_tray(z):
        status,_,yy=capsules(z)
        return status+round(22*z.k),yy
    s.click(*trial_tray(s))
    def mini_panel(z):
        if len(z.bands)!=2 or z.center: return False
        x,y,r,b=z.bands[0]
        valid=[(152,64)]+[(20+min(n,5)*44,20+min(4,(n+4)//5)*44) for n in range(1,21)]
        return any(abs((r-x)/z.k-w)<3 and abs((b-y)/z.k-h)<3 for w,h in valid) and abs((r+x)/2-trial_tray(z)[0])<10*z.k and 0<z.bands[-1][1]-b<15*z.k
    tray=observe('compact tray above its own anchor',mini_panel,6)
    # These five synthetic icons are served only in the private fixture.
    def tray_drag(z,a,b):
        assert z.w==own().get('input') and wait(pi.proc,0)==258 and cfg.is_relative_to(folder)
        for msg,xy in [(0x201,a),(0x200,b),(0x202,b)]:
            ox,oy=rect(z.w)[:2]
            dx,dy=xy[0]-ox,xy[1]-oy
            post(z.w,msg,0 if msg==0x202 else 1,(dx&65535)|((dy&65535)<<16))
    def local_pins():
        return tomllib.loads(cfg.read_text('utf8'))['bar'].get('tray_pins',[])
    orig,far,ty=capsules(tray)
    left,top,r,b=tray.bands[0]
    assert abs((r-left)/tray.k-240)<3 and not local_pins()
    icon=(left+round(32*tray.k),top+round(32*tray.k))
    arrow=trial_tray(tray)
    tray_drag(tray,icon,arrow)
    pinned=observe('drag mock tray icon onto status capsule',lambda z:len(z.bands)==2 and local_pins()==['accessible:mock1:0'],6)
    near,right,yy=capsules(pinned)
    assert abs(orig-near-32*pinned.k)<=1 and right==far
    x,y,r,b=pinned.bands[0]
    assert abs((r-x)/pinned.k-196)<3
    tray_drag(pinned,(near+round(22*pinned.k),yy),((x+r)//2,(y+b)//2))
    tray=observe('drag pinned icon back and persist unpin',lambda z:mini_panel(z) and not local_pins(),6)
    assert capsules(tray)[:2]==(orig,far)
    tray.click(*trial_tray(tray))
    s=observe('close tray at same anchor',lambda z:z.layout('dock') and len(islands())==1,5)
    assert all(k not in conf['status']['hidden'] for k in ('battery','sound','network','clock'))
    def calendar_point(z):
        _,right,yy=capsules(z)
        return right-round(44*z.k),yy
    # A fixture battery is required. In Split, 44 DIP for the tray + 10
    # for the divider + 3 x 32 for the icons + a 76/88 DIP clock gives
    # 226/238 DIP. A visible percentage adds 32 DIP. Reject a missing
    # battery before a click could accidentally open the calendar.
    status_anchor=capsules(s)
    status_left,status_right,status_y=status_anchor
    status_width=(status_right-status_left)/s.k
    has_percent=any(abs(status_width-w)<3 for w in (258,270))
    assert has_percent or any(abs(status_width-w)<3 for w in (226,238)),('Expected network, speaker, battery and clock',status_width)
    log('Quick settings group, width DIP',status_width,'battery percentage visible',has_percent)
    offsets={'network':64,'speaker':96,'battery':128,'network/speaker seam':80,'speaker/battery seam':112}
    if has_percent:
        offsets['battery percentage']=157

    def click_quick(z,entry):
        assert capsules(z)==status_anchor,('Status group moved',entry,status_anchor,capsules(z))
        z.click(status_left+round(offsets[entry]*z.k),status_y)

    def quick_panel(label,height):
        def matches(z):
            if z.center or len(z.bands)<2:
                return False
            x,y,r,b=z.bands[-2]  # The panel immediately above the Dock.
            return abs((r-x)/z.k-368)<4 and abs((b-y)/z.k-height)<4
        return observe(label,matches,6)

    # Navigate only on the private desktop. The Bluetooth chevron and the
    # output row open lists. Never press a radio switch, slider, mute button,
    # device row or Windows settings shortcut, even with simulated devices.
    def open_quick(z,entry):
        click_quick(z,entry)
        return quick_panel(entry+' opens quick settings',296)

    def close_quick(z,entry,source='quick settings'):
        click_quick(z,entry)
        return observe(entry+' closes '+source,lambda v:v.layout('dock') and len(islands())==1,5)

    def open_detail(z,page):
        dx,dy={'Bluetooth':(334,46),'sound output':(320,200),'mixer':(55,258),'mic':(141,258),'power':(227,258)}[page]
        x,y,_,_=z.bands[-2]
        z.click(x+round(dx*z.k),y+round(dy*z.k))
        return quick_panel('open '+page+' details',336)

    # Opening from each icon and closing from its neighbour must never
    # replace the panel with a second popup. Exercise both Back buttons.
    for first,last,page in [('network','speaker','Bluetooth'),('speaker','battery','sound output'),('network','speaker','mixer'),('speaker','battery','mic'),('battery','network','power')]:
        detail=open_detail(open_quick(s,first),page)
        x,y,_,_=detail.bands[-2]
        detail.click(x+round(33*detail.k),y+round(34*detail.k))
        main=quick_panel('return from '+page+' to quick settings',296)
        s=close_quick(main,last)
    s=close_quick(open_quick(s,'battery'),'network')
    s=close_quick(open_quick(s,'network/speaker seam'),'speaker/battery seam')
    if has_percent:
        s=close_quick(open_quick(s,'battery percentage'),'battery')
    # From a child page a group click dismisses the entire popup, even
    # when it comes from a different icon than the one that opened it.
    for first,last,page in [('battery','speaker','Bluetooth'),('speaker','network','sound output')]:
        detail=open_detail(open_quick(s,first),page)
        s=close_quick(detail,last,page+' details')
    s.click(*calendar_point(s))
    month=observe('calendar from date',lambda z:expanded(z) and any(373*z.k<=r-x<=395*z.k and b-y>220*z.k for x,y,r,b in z.bands),6)
    month.click(*calendar_point(month))
    s=observe('close calendar from date',lambda z:z.layout('dock') and len(islands())==1,5)

    s=check_immersion(s)

    st=json.loads(ic.read_text('utf-8-sig'))
    log('WPF style',[(k,st[k]) for k in ('Style','LineTop','LineThickness','LineLength','Width','Height','ShowTrayIcon','UsageAutoSync','QuotaAlerts')])
    assert st['LineTop']==0 and st['Style']==2 and not st['ShowTrayIcon'] and st['UsageAutoSync'] and not st['QuotaAlerts']
    assert st['LumaUsageVersion']==2 and 'LiveAccountQuota' not in st and all(not a['LiveQuota'] for a in st['Apps'])
    assert [a['QuotaSource'] for a in st['Apps'] if a['Enabled']]==['codex','antigravity'] and not st['ShowOpenCodeQuota']
    assert not (ic.parent/'quota.txt').exists()
    # Only a local setting in this specific test copy is changed.
    def option(k,a,b):
        t=cfg.read_text('utf8')
        assert k+' = '+a in t
        cfg.write_text(t.replace(k+' = '+a,k+' = '+b,1),'utf8')
    def waitfor(label,f,timeout=8):
        until=time.time()+timeout
        while time.time()<until:
            if f():
                log('OK',label)
                return
            time.sleep(.12)
        raise AssertionError(label)
    option('island_gap','0.0','9.0')
    waitfor('live host to WPF 0 to 9',lambda:pos(9))
    log('WPF at 9',islands())
    option('island_gap','9.0','0.0')
    waitfor('live host to WPF 9 to 0',lambda:pos(0))
    option('classic_island','true','false')
    s=observe('switch to original capsule',lambda z:z.layout('split') and not islands() and config_mode()=='split',5)
    assert s.bands[0][1]==0
    capsule_regions(s,'split','Split without WPF')
    option('classic_island','false','true')
    s=observe('line again',lambda z:z.layout('dock') and len(islands())==1,5)
    capsule_regions(s,'split','Split WPF restored')
    # Layout now belongs to Settings alone. Exercise the same live configuration
    # changes in this private copy and keep checking the resulting hit regions.
    option('fusion','"split"','"dock"')
    s=idle('dock')
    capsule_regions(s,'dock','Dock only')
    s=check_home_menu(s,'dock')
    option('fusion','"dock"','"merged"')
    s=idle('merged')
    spans,yy=capsule_regions(s,'merged','Merged')
    # Home sits immediately before the launcher in the merged capsule.
    s.click(spans[0][0]+round(28*s.k),yy)
    home=observe('Merged Home from left readout',home_rect,6)
    left,up,right,down=home_rect(home)
    home.click(right-round(36*home.k),up+round(43*home.k))
    s=idle('merged')
    s=check_launcher(s,'merged')
    s=check_home_menu(s,'merged')
    option('fusion','"merged"','"split"')
    s=observe('split again',lambda z:z.layout('dock') and len(islands())==1 and config_mode()=='split',5)
    capsule_regions(s,'split','Split restored')

    # Drag only the private LumaDeck input HWND, even across transparent
    # coordinates. The desktop origin of that HWND follows the launcher.
    def snap_saved(at_edge):
        try:
            return tomllib.loads(cfg.read_text('utf8'))['general']['launcher_at_edge'] is at_edge
        except (OSError, KeyError, tomllib.TOMLDecodeError):
            return False
    def drag_launcher(z,to_edge):
        name='edge' if to_edge else 'apps'
        spans,yy=capsule_regions(z,label='before drag '+name,at_edge=not to_edge)
        start=sum(spans[0])//2
        # Aim beside the *current* left edge of the icon row when attaching.
        # The launcher and apps only move right by 24 DIP on button release.
        target=round(28*z.k) if to_edge else spans[1][0]-round(28*z.k)
        halfway=(start+target)//2
        assert abs(target-start)>40*z.k,('No room for drag',start,target)
        assert snap_saved(not to_edge)
        def mouse(msg,x):
            ox,oy=rect(z.w)[:2]
            dx,dy=x-ox,yy-oy
            assert -32768<=dx<=32767 and -32768<=dy<=32767
            post(z.w,msg,0 if msg==0x0202 else 1,(dx&65535)|((dy&65535)<<16))
        def row(v):
            return sorted((l,r) for l,t,r,b in v.boxes if t<=yy<b)
        def reached(v,x):
            cells=row(v)
            return v.w==z.w and v.layout('dock') and len(cells)==3 and abs(sum(cells[0])/2-x)<=2*v.k
        def held_geometry(v,stage):
            cells,_=capsule_regions(v,at_edge=None)
            assert cells[1:]==spans[1:] and v.bands[-1][1::2]==z.bands[-1][1::2],('Dock shifted while dragging',stage,spans,cells)
            log('Application center and status unchanged',name,stage,'launcher x',sum(cells[0])/2,
                'apps x',centers(cells)[1],'status',cells[2])
            return cells
        hover(z,start,yy)
        mouse(0x0201,start)  # WM_LBUTTONDOWN with MK_LBUTTON
        release_x=start
        try:
            time.sleep(.450)
            release_x=halfway
            mouse(0x0200,halfway)
            partial=observe('Launcher drag midpoint -> '+name,lambda v:reached(v,halfway),4,stable=.09)
            moving=held_geometry(partial,'midpoint')
            log('Launcher drag path',name,'hold ms',450,'from',start,'through',sum(moving[0])/2,'to',target)
            release_x=target
            mouse(0x0200,target)
            held=observe('Launcher reaches '+name+' before release',lambda v:reached(v,target),4,stable=.09)
            before=held_geometry(held,'before release')
            distance=before[0][0] if to_edge else before[1][0]-before[0][1]
            assert abs(distance-8*z.k)<=1,('Unexpected gap before release',name,distance,before)
        finally:
            mouse(0x0202,release_x)  # WM_LBUTTONUP, including a failed observation
        setting='launcher_at_edge='+str(to_edge).lower()
        # A persisted option alone is not proof that the input regions
        # have moved. Wait for the new geometry to settle as well.
        shift=(-24 if to_edge else 24)*z.k
        before_apps=centers(before)[1]
        before_launcher=sum(before[0])/2
        def settled(v):
            if not v.layout('dock') or len(islands())!=1 or not snap_saved(to_edge):
                return False
            current=row(v)
            if len(current)!=3:
                return False
            group_x,apps_x=centers(current)
            return (abs((apps_x if to_edge else group_x)-getsys(0)/2)<=1 and
                    abs(apps_x-before_apps-shift)<=1 and
                    abs(sum(current[0])/2-before_launcher-(0 if to_edge else shift))<=1)
        placed=observe('Launcher snap saved '+setting,settled,8,stable=.55)
        cells,_=capsule_regions(placed,label='after drop '+name,at_edge=to_edge)
        group_x,apps_x=centers(cells)
        launcher_x=sum(cells[0])/2
        assert cells[2]==spans[2] and placed.bands[-1][1::2]==z.bands[-1][1::2],('Status shifted after drop',spans,cells)
        assert abs(apps_x-before_apps-shift)<=1,('Wrong app shift after release',before_apps,apps_x,shift)
        assert abs(launcher_x-before_launcher-(0 if to_edge else shift))<=1,('Wrong launcher shift after release',before_launcher,launcher_x)
        log('Recentered after release',name,'apps x',before_apps,'->',apps_x,'launcher x',before_launcher,'->',launcher_x,
            'app shift DIP',round((apps_x-before_apps)/z.k,3),'group x',group_x,'status unchanged',cells[2])
        hover(placed,*mid,leave=True)
        return placed

    s=drag_launcher(s,True)
    s=check_launcher(s,at_edge=True)
    # Restart this copy in its original private desktop and fixture mode.
    # The file and the actual hit region must agree before and after restart.
    assert run('--quit')==0
    stopped()
    time.sleep(.9)
    assert not islands() and not (ic.parent/'crash.log').exists()
    assert snap_saved(True)
    assert tomllib.loads(cfg.read_text('utf8'))['general']['smart_immersion'] is True
    log('Installed preference saved ON after exit')
    release(pi.proc)
    pi=PI()
    run('',True,fixture=True)
    s=observe('WPF and Dock after launcher restart',
              lambda v:v.layout('dock') and len(islands())==1 and config_mode()=='split' and snap_saved(True),12,stable=1.1)
    capsule_regions(s,label='restarted',at_edge=True)
    log('Launcher snap persisted after restart','launcher_at_edge=true')
    s=drag_launcher(s,False)
    s=check_launcher(s)
    capsule_regions(s,label='default restored')
    log('Launcher snap returned to apps','launcher_at_edge=false')
    choose(s,'immersion')
    s=observe('Installed smart immersion switched off again',lambda z:(cfg.parent/'immersion-status.txt').read_text('utf8').strip()=='paused' and z.layout('dock'),9)
    choose(s,'settings')
    def settings_windows():
        result=[]
        for pid,hwnd,box in island_frames():
            title=create_unicode_buffer(128)
            gettext(hwnd,title,len(title))
            if title.value=='LumaDeck 设置': result.append((pid,hwnd))
        return result
    waitfor('Dock opens the combined settings in the island process',lambda:len(settings_windows())==1)
    first=settings_windows()
    assert first[0][0]==next(p for p,h,_ in island_frames() if h!=first[0][1])
    assert run('')==0
    time.sleep(.75)
    assert settings_windows()==first and not expanded(inspect())
    log('Second launch activates the same WPF settings, no old Dock popup')
    # The controls must use per-pixel alpha. A native window region here
    # would hard-cut the outer arc even when the WPF preview looks smooth.
    settings_hwnd=first[0][1]
    style=api(user,'GetWindowLongW',DWORD,HWND,c_int)
    assert isvisible(settings_hwnd) and style(settings_hwnd,-20)&0x80000
    region=rgn(0,0,0,0)
    assert region
    try:
        assert reg(settings_hwnd,region)==0 and isvisible(settings_hwnd)
    finally:
        freergn(region)
    log('Settings have per-pixel alpha without a binary window clip')
    # A single new task on this private desktop belongs to the settings HWND.
    def apps_span(z):
        spans,yy=capsule_regions(z)
        left,right=spans[1]
        return right-left,right-round(26*z.k),yy
    previous=apps_span(s)[0]
    dock=observe('Dock lists the settings window',
                 lambda z:z.layout('dock') and abs(apps_span(z)[0]-previous-42*z.k)<2,5)
    _,icon_x,icon_y=apps_span(dock)
    l,t,r,b=rect(settings_hwnd)
    ratio=(r-l)/(b-t)
    minimized=api(user,'IsIconic',BOOL,HWND)
    minimize=api(user,'ShowWindowAsync',BOOL,HWND,c_int)
    for via_preview in (True,False):
        assert settings_windows()==first and minimize(settings_hwnd,6)
        waitfor('Minimize the private settings window',lambda:minimized(settings_hwnd))
        dock=inspect()
        assert apps_span(dock)[1:]==(icon_x,icon_y)
        if via_preview:
            hover(dock,icon_x,icon_y)
            panel=observe('Preview of minimized LumaDeck settings',lambda z:len(z.bands)==2 and z.bands[0][3]-z.bands[0][1]>75*z.k,5)
            left,top,right,bottom=panel.bands[0]
            # A half DIP per side, with at least one physical pixel for focus.
            rim=max(1,0.5*panel.k)
            preview_ratio=(right-left-2*rim)/(bottom-top-2*rim)
            assert abs(preview_ratio/ratio-1)<.01,(preview_ratio,ratio)
            log('Settings image and source ratios',preview_ratio,ratio)
            card_center=((left+right)//2,(top+bottom)//2)
            hover(panel,*card_center)
            panel.click(*card_center)
        else:
            dock.click(icon_x,icon_y)
        via='preview' if via_preview else 'icon'
        waitfor('Restore the same settings HWND from '+via,lambda:settings_windows()==first and not minimized(settings_hwnd))
        hover(inspect(),0,0,True)
        observe('Dismiss preview after '+via,lambda z:z.layout('dock'),5)
        assert not style(settings_hwnd,-20)&8  # WS_EX_TOPMOST
    assert run('--quit')==0
    stopped()
    time.sleep(.9)
    assert not islands() and not (ic.parent/'crash.log').exists()
    assert snap_saved(False)
    assert tomllib.loads(cfg.read_text('utf8'))['general']['smart_immersion'] is False
    log('Installed preference saved OFF after exit')
    # Restart only this private copy with a synthetic Codex session.
    import datetime
    release(pi.proc)
    pi=PI()
    st=json.loads(ic.read_text('utf-8-sig'))
    for app in st['Apps']: app['Enabled']=app['QuotaSource']=='codex'
    assert sum(a['Enabled'] for a in st['Apps'])==1
    st['LastPage']=0
    st.pop('LumaUsageVersion',None)
    st['UsageAutoSync']=False
    ic.write_text(json.dumps(st,ensure_ascii=False),'utf-8')
    codex=folder/'fixture'
    (codex/'sessions').mkdir(parents=True)
    now=datetime.datetime.now().astimezone()
    events=[dict(type='turn_context',payload=dict(model='test-sample'))]
    for i in (1,2):
        events.append(dict(timestamp=(now-datetime.timedelta(days=2-i)).isoformat(),type='event_msg',payload=dict(
           type='token_count',info=dict(total_token_usage=dict(total_tokens=i*120),last_token_usage=dict(input_tokens=100,cached_input_tokens=30,output_tokens=20)),
           rate_limits=dict(primary=dict(used_percent=25,window_minutes=300,resets_at=int(now.timestamp())+3600)))))
    (codex/'sessions/test.jsonl').write_text(''.join(json.dumps(v)+'\n' for v in events),'utf8')
    cache=ic.parent/'usage-last-seen.json'
    run('',True,codex_home=codex)
    s=observe('fresh standalone host for synthetic migration',lambda z:z.layout('dock') and len(islands())==1,9)
    assert tomllib.loads(cfg.read_text('utf8'))['general']['smart_immersion'] is False
    capsule_regions(s,label='restarted at default')
    waitfor('migrated old preferences',lambda:json.loads(ic.read_text('utf-8-sig')).get('LumaUsageVersion')==2)
    assert not cache.exists()
    option('show_quota','false','true')
    waitfor('manual enable reads two local days',cache.exists)
    seen=json.loads(cache.read_text('utf-8-sig'))['Providers']
    assert len(seen)==1 and len(seen[0]['Days'])==2 and all(d['Model']=='test-sample' and d['Output']==20 for d in seen[0]['Days'])
    assert all(not a['LiveQuota'] for a in json.loads(ic.read_text('utf-8-sig'))['Apps'])
    option('show_quota','true','false')
    waitfor('disabled clears only private aggregate',lambda:not cache.exists())
    assert run('--quit')==0
    stopped()
    time.sleep(1)
    assert not islands() and not (ic.parent/'crash.log').exists()
    log('PASS: AI event allowlist, all 12 AI reminders, fullscreen deferral and visible Dock, footer-free round launcher, search inside launcher, Home from both Dock menus and merged left readout, shared network/speaker/battery quick settings including seams, Bluetooth and sound output navigation and dismissal, right-click settings, calendar and tray open & close, native notifications preserved by config, margins, layouts, history, opt out, exit, normal and maximized windows, three aligned capsules in Split with and without WPF, Dock and Merged, attached group centered, detached apps centered, 450 ms long press and drag in both directions with apps fixed until release, 24 DIP recenter on release, left snap persisted after restart, restored snap beside apps, unchanged status and both gaps pass through, full-width 2 px edge only with drawing surface hidden, quarter and center edge hover recall, immersive toggle, fullscreen Rust input suppression and same WPF window hide and restore, isolated taskbar flashes and mixed chat 200/144/40/77 DIP hints and 2 px edge, distinct WeChat and QQ clicks, native notification yield, hidden in fullscreen and on visible Dock, private focus preserved')
except Exception:
    log('Failure',shown(), 'WPF',islands(),'mode',config_mode())
    last=inspect()
    if last: log('Bands',last.bands)
    for f in [folder/'LumaDeck.data/Island/crash.log',folder/'LumaDeck.data/crash.txt']:
        if f.exists(): log('Local diagnostic file created',f.name)
    raise
finally:
    if pi.proc:
        if wait(pi.proc,0)!=0:
            host=own().get('LumaDeckHost')
            if host:
                try:
                    post(host,register('LumaDeckCall'),2,0,'LumaDeckHost')
                except (RuntimeError,OSError):
                    pass
            if wait(pi.proc,3000)!=0:
                end(pi.proc,1)
                wait(pi.proc,3000)
        release(pi.proc)
    close(desk)
