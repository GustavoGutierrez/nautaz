#!/usr/bin/env python3
"""Real native smoke. Requires a built CEF executable, normal user, display and
LD_LIBRARY_PATH containing libcef.so's directory.
Usage: python3 examples/smoke.py /absolute/path/nautaz [--desktop]
No third-party Python dependencies.

Freshness protocol: read status.frameGeneration before an action, wait until it exceeds that
baseline (CEF coalesces paints, so one frame may be all an action produces) and then stops
changing, then screenshot with min_generation=baseline+1. This proves a frame was painted after
the baseline was read, not that the effect is rendered: the input effect is asserted through
the fixture server, not through pixels.
"""
import http.server, json, pathlib, queue, struct, subprocess, sys, threading, time, urllib.parse

reports = {}

class Fixture(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        u = urllib.parse.urlparse(self.path)
        if u.path == '/report':
            q = urllib.parse.parse_qs(u.query)
            reports[q['tag'][0]] = q['v'][0]
            self.send_response(204); self.end_headers(); return
        body = b'''<!doctype html><meta charset="utf-8"><style>body{margin:0;font:20px sans-serif}input{position:absolute;left:20px;top:20px;width:200px;height:40px}button{position:absolute;left:20px;top:90px;width:200px;height:40px}</style><input id="n" aria-label="Name"><button onclick="this.textContent='Saved';fetch('/report?tag=saved&v='+encodeURIComponent(document.getElementById('n').value))">Save</button>'''
        self.send_response(200); self.send_header('Content-Type','text/html');self.end_headers();self.wfile.write(body)
    def log_message(self, *_): pass

server=http.server.ThreadingHTTPServer(('127.0.0.1',0),Fixture)
threading.Thread(target=server.serve_forever,daemon=True).start()
args=[sys.argv[1]]+([] if '--desktop' in sys.argv else ['--service'])
p=subprocess.Popen(args,stdin=subprocess.PIPE,stdout=subprocess.PIPE,text=True,bufsize=1)
responses=queue.Queue()
def read():
    for line in p.stdout:
        try: responses.put(json.loads(line))
        except ValueError: print('Non-JSON stdout:',line,file=sys.stderr)
threading.Thread(target=read,daemon=True).start()
counter=0
def call(method,params=None,ok=True):
    global counter
    counter+=1
    c={'id':str(counter),'method':method}
    if params is not None:c['params']=params
    p.stdin.write(json.dumps(c)+'\n');p.stdin.flush()
    r=responses.get(timeout=15)
    assert r['id']==str(counter),r
    if not ok:
        assert not r['ok'],r
        return r['error']
    assert r['ok'],r
    return r['result']
def loaded(space):
    end=time.monotonic()+10
    while time.monotonic()<end:
        s=call('status',{'space':space})
        if s['phase']=='loaded':return
        assert s['phase']!='failed',s
        time.sleep(.05)
    raise AssertionError('load timeout')
try:
    print(call('capabilities'))
    a=call('space.create',{'viewport':{'width':800,'height':600}})['space']
    b=call('space.create',{'viewport':{'width':390,'height':844}})['space']
    for space in [a,b]:
        call('navigate',{'space':space,'url':f'http://127.0.0.1:{server.server_port}'})
        loaded(space)
    def generation(space): return call('status',{'space':space})['frameGeneration']
    def wait_fresh(space, baseline, settle=.3):
        """Wait for a frame newer than baseline, then for the generation to stay stable."""
        end=time.monotonic()+10
        last,since=None,time.monotonic()
        while time.monotonic()<end:
            g=generation(space)
            if g!=last: last,since=g,time.monotonic()
            if g>baseline and time.monotonic()-since>=settle: return baseline+1
            time.sleep(.05)
        raise AssertionError('no fresh frame after action')
    baseline=generation(a)
    call('click',{'space':a,'x':80,'y':40})
    call('type',{'space':a,'text':'Gus'})
    call('click',{'space':a,'x':80,'y':110})
    required=wait_fresh(a,baseline)
    image=call('screenshot',{'space':a,'min_generation':required})
    assert image['frameGeneration']>=required,image
    # Effect proof: the page itself reported the typed value after the button click.
    end=time.monotonic()+5
    while 'saved' not in reports and time.monotonic()<end: time.sleep(.05)
    assert reports.get('saved')=='Gus',reports
    # A generation that cannot exist yet must be rejected, never silently served.
    stale=call('screenshot',{'space':a,'min_generation':image['frameGeneration']+10**6},ok=False)
    assert 'STALE_FRAME' in stale['message'],stale
    data=pathlib.Path(image['path']).read_bytes()
    assert data[:8]==b'\x89PNG\r\n\x1a\n'
    assert struct.unpack('>II',data[16:24])==(800,600)
    call('space.close',{'space':a})
    assert len(call('space.list'))==1
    call('shutdown');p.wait(timeout=10)
    assert p.returncode==0
    print('PASS native smoke (fresh-frame capture, input effect confirmed by page, stale generation rejected). Session isolation: examples/e2e_s1.py.')
finally:
    if p.poll() is None:p.terminate()
    try:p.wait(timeout=5)
    except subprocess.TimeoutExpired:p.kill();p.wait()
    server.shutdown();server.server_close()
