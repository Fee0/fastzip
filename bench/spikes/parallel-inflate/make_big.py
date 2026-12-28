"""One 418 MB file from three test sets, as a single deflate stream: python make_big.py <target folder>"""
import zipfile,glob,os,sys
o=sys.argv[1]; C=os.path.join(os.path.dirname(os.path.abspath(__file__)),"../../corpus/")
with zipfile.ZipFile(o+'/big.zip','w',zipfile.ZIP_DEFLATED,compresslevel=6) as z:
    with z.open('big.tar','w',force_zip64=False) as f:
        for d in ('silesia','enwik8','source'):
            for r,_,n in sorted(os.walk(C+d)):
                for x in sorted(n): f.write(open(os.path.join(r,x),'rb').read())
