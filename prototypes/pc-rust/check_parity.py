import ast,sys,random,subprocess,zipfile,hashlib,json,tempfile,time,statistics
from pathlib import Path
from unittest.mock import patch
sys.path.insert(0,str(Path.cwd()))
import main
from backend import desktop_records as dr
base=Path('.runtime/parity')
root=base/'unpacked/gf2gacha_XKL/_internal'
def api(src):
    return next(ast.literal_eval(f.body[1].value) for f in ast.walk(ast.parse(src)) if isinstance(f,ast.FunctionDef) and f.name=='_create_js_api')
orig=api(subprocess.check_output(['git','show','HEAD:main.py']).decode('utf8'))
app=main.GachaApp.__new__(main.GachaApp)
assert tuple(vars(app._create_js_api()))==orig
print('API',len(orig))
assert not subprocess.check_output(['git','diff','HEAD','--','frontend'])
with zipfile.ZipFile(base/'beta2.zip') as z:
    for f in z.namelist():
        p=base/'unpacked'/f
        assert z.read(f)==p.read_bytes()
    assert not any(set(Path(f).parts)&{'records','certs','localdata','logs','cache'} for f in z.namelist())
js=next((root/'frontend/dist/assets').glob('*.js')).read_text('utf8')
assert '2.0.0-beta.2' in js and '导入旧版记录' not in js and 'get_community_status' in js
with patch.object(sys,'frozen',True,create=True),patch.object(sys,'_MEIPASS',str(root.resolve()),create=True):
    assert dr.native()
rng=random.Random(1234)
def pages(ts,kind):
    return app._rebuild_pages([dict(time=t,item=kind,index=i) for i,t in enumerate(ts)])
def compare(a,b):
    with patch.object(dr,'native',return_value=None):
        ref=app._merge_pool_data(a,b)
    assert app._merge_pool_data(a,b)==ref
for i in range(500):
    compare(*(pages(sorted(rng.choices(range(40),k=rng.randrange(120)),reverse=True),j) for j in range(2)))
compare(pages([1,3],1),[])
compare(pages([1]*101,1),[])
a,b=pages(range(50000,0,-1),1),pages(range(40000,-10000,-1),2)
compare(a,b)
for fn in [None,dr.native()]:
    with patch.object(dr,'native',return_value=fn):
        times=[]
        for i in range(5):
            t=time.perf_counter()
            app._merge_pool_data(a,b)
            times.append((time.perf_counter()-t)*1000)
        print('Rust' if fn else 'Python',round(statistics.median(times),1))
with tempfile.TemporaryDirectory() as d:
    old=Path(d)/'old';dest=Path(d)/'new';old.mkdir();dest.mkdir()
    for n in ['1','2']:(old/(n+'.json')).write_text('{}')
    (dest/'2.json').write_text('{"existing":true}')
    dr._copy_once(old,dest)
    assert (dest/'1.json').read_text()=='{}' and (dest/'2.json').read_text()=='{"existing":true}'
    (dest/'1.json').unlink();dr._copy_once(old,dest)
    assert not (dest/'1.json').exists()
print('PASS 503 cases and migration')
