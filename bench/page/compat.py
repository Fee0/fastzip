"""Lets every built library read the given sets in memory and stores what fails: python compat.py <sets, comma separated> <out.json>"""
import sys,json,pathlib,subprocess,concurrent.futures as cf
sys.path.insert(0,str(pathlib.Path(__file__).resolve().parents[1])); import run
run.WORK.mkdir(exist_ok=True); run.TIMEOUT=120
jobs=[]; names=[]
for d in sorted((run.B/'adapters').iterdir()):
    exe=run.B/'target/release'/f'bench-{d.name}.exe'
    if exe.exists():
        for l in subprocess.run([exe,'list'],capture_output=True,text=True).stdout.splitlines():
            c=json.loads(l); names.append((c['op'],c['mt'],c['variant']))
            if c['op']=='read': jobs+=[(exe,c,s) for s in sys.argv[1].split(',')]
with cf.ThreadPoolExecutor(4) as p: rs=list(p.map(lambda j:run.measure(*j,run.WORK),jobs))
print(len(rs),'checks,',sum('error' in r for r in rs),'failed')
for r in rs:
    if r.get('error'): print(r['set'],'|',r['variant'],'|',r['error'][:170])
json.dump(rs,open(sys.argv[2],'w'))
print(sorted(names))
