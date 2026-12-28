"""The most that parallel unpacking can gain: fastzip on its own archive, which has independent blocks, against a foreign one."""
import pathlib,subprocess,shutil,time,os,random,statistics as st
B=pathlib.Path(__file__).resolve().parents[2].as_posix()+"/"; F=B+"../target/release/fastzip"; W=B+"work/ceiling/"; C=B+"corpus/"
os.makedirs(W); own=W+"own.zip"
subprocess.run([F,"c",C+"enwik8","-o",own],check=True,capture_output=True)
A={}
for n,z in (("foreign",C+"enwik8.zip"),("own",own)):
    for t in (1,4,16):
        A[f"to disk {n} -t{t}"]=lambda d,z=z,t=t:[F,"x",z,"-d",d,"-t",str(t)]
        A[f"in memory {n} -t{t}"]=lambda d,z=z,t=t:[F,"t",z,"-t",str(t)]
T={k:[] for k in A}
for i in range(7):
    for k in random.sample(list(A),len(A)):
        d=W+f"x{i}{list(A).index(k)}"; time.sleep(.5); b=time.perf_counter(); r=subprocess.run(A[k](d),capture_output=True,text=True); T[k].append(time.perf_counter()-b); assert r.returncode==0,(k,r.stderr)
for k,x in sorted(T.items()): print(f"{k:26} median {100/st.median(x):5.0f} MB/s  best {100/min(x):5.0f}")
shutil.rmtree(W)
