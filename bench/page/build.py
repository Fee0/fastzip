"""Fills page.html with the results and writes index.html, one page without other files: python build.py"""
import json,random,statistics as st,sys,pathlib
P=pathlib.Path(__file__).resolve().parent; B=P.parent
# These lines are the run of 2026-12-29 with the new sets. Zipping was measured again on 2026-12-30, after fastzip changed its compressor.
L=[json.loads(l) for l in open(B/'results/compare.jsonl')]
key=lambda r:(r['op'],r['set'],r['mt'])
again={key(r):r for r in L[107:]}; L=[again.get(key(r),r) for r in L[63:103]]
random.seed(1); cases=[]
for r in L:
    m=r['mbps']; o=next(iter(m)); riv=max((v for v in m if v!=o),key=lambda v:m[v]['median']); T,U=m[o]['times'],m[riv]['times']
    b=sorted(st.median(random.choices(U,k=len(U)))/st.median(random.choices(T,k=len(T))) for _ in range(1000))
    cases.append({'op':r['op'],'set':r['set'],'mt':r['mt'],'ci':[b[25],b[975]],'v':[[v.replace('fastzip[1 thread]','fastzip'),x['median']] for v,x in m.items()]})
sizes={r['set']:{'fastzip':r['mbps']['fastzip']['zip_bytes']/1e6,'ldeflate':r['mbps']['ldeflate']['zip_bytes']/1e6,'zip':r['mbps']['zip+rayon']['zip_bytes']/1e6} for r in L if r['op']=='write' and r['mt']}
t={r['set']:r['mbps'] for r in map(json.loads,open(B/'results/tools.jsonl')) if r['set'] in('database','mixed')}
g=lambda s,k:[['fastzip',t[s][k+'|fastzip']],['Zipflare',t[s][k+'|Zipflare']],['7-Zip',t[s][k+'|7-Zip -mx1']]]
tools=[['Zip the database','1,056 MB in one file',g('database','zip')],['Zip the mixed project','4,820 files, 489 MB',g('mixed','zip')],['Unzip its own database ZIP','each program reads the ZIP it made',g('database','unzip own')],['Unzip a Python-made database ZIP','the same ZIP for all three',g('database','unzip foreign')]]
R=json.load(open(P/'compat.json')); ours=lambda r:'os error 3' in r['error'] or (r['lib']=='zip-codec' and r['error']=='error: not a file')
rows={}
for r in R:
    if r.get('error'): rows.setdefault(r['lib'],{})[r['set']]='untested' if ours(r) else 'fails'
rows={k:v for k,v in rows.items()}
compat={'total':len({r['lib'] for r in R}),'rows':sorted(rows.items())}
times={}
for r in map(json.loads,open(B/'results/cores.jsonl')):
    if r['op']=='create' and r['started']<'2026-12-30': continue
    times.setdefault((r['op'],r['set'],r['who'],r['cores'],r['threads']),[]).extend(r['times'])
import importlib; sys.path.insert(0,str(B)); MB=importlib.import_module('run').MANIFEST
cores=[{'op':o,'set':s,'who':w,'c':c,'t':t,'v':MB[s]['bytes']/1e6/st.median(x)} for (o,s,w,c,t),x in sorted(times.items())]
d=json.dumps({'cores':cores,'cases':cases,'sizes':sizes,'tools':tools,'compat':compat},separators=(',',':'))
(P/'index.html').write_text((P/'page.html').read_text(encoding='utf-8').replace('/*DATA*/',d),encoding='utf-8'); print(len(d),compat)
one=sorted(max(v for n,v in c['v'][:1])/max(v for n,v in c['v'][1:]) for c in cases if not c['mt']); print(len(one),[round(x,2) for x in one])
