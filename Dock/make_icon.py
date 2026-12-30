"""LumaDeck's three rounded strokes, matching the in-app mark. No third-party tooling."""
from pathlib import Path
from struct import pack
def pixel(x,y):
    t=max(abs(x)-7,0)**2+max(abs(y)-7,0)**2
    if t>49: return (0,0,0,0)
    for i,(px,py,h) in enumerate([(-6,1.5,11),(0,0,18),(6,-1.5,11)]):
        if (x-px)**2+max(abs(y-py)-(h/2-2.5),0)**2<=6.25:
            return ((199,230,103,255),(223,219,114,255),(255,202,130,255))[i]
    v=int(18*(14-y)/28+9*(14-x)/28)
    return (47+v,27+v,13+v,255) if t<38 else (92,71,58,255)
def raster(n):
    data=bytearray()
    for j in reversed(range(n)):
        for i in range(n):
            ps=[pixel((i+a)*32/n-16,(j+b)*32/n-16) for a in (.25,.75) for b in (.25,.75)]
            vis=[p for p in ps if p[3]]
            data.extend([sum(p[c] for p in vis)//max(1,len(vis)) for c in range(3)]+[len(vis)*255//4])
    return pack('<IiiHHIIiiII',40,n,2*n,1,32,0,len(data),0,0,0,0)+data+bytes(n*((n+31)//32)*4)
sizes=[16,24,32,48,64,96,128,256]
head=pack('<HHH',0,1,len(sizes))
data=b''
for n in sizes:
    dib=raster(n)
    head+=pack('<BBBBHHII',n%256,n%256,0,0,1,32,len(dib),6+16*len(sizes)+len(data))
    data+=dib
Path('crates/shell/res/lumadeck.ico').write_bytes(head+data)
