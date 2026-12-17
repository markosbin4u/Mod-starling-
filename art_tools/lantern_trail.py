#!/usr/bin/env python3
"""Deterministic Waylight art generator; run from any directory."""
from pathlib import Path
from random import Random
from math import sin, cos, pi, hypot
import struct
import zlib

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / 'mods/waylight/assets/waylight/textures/gui/sprites'
ART = {}
BAYER = ((0, 8, 2, 10), (12, 4, 14, 6), (3, 11, 1, 9), (15, 7, 13, 5))
CLEAR = (0,0,0,0)

def rgba(s):
    return (*bytes.fromhex(s),255)

def image(w,h, color=CLEAR):
    return [[color]*w for _ in range(h)]

def put(a,x,y,c):
    if 0<=y<len(a) and 0<=x<len(a[0]): a[y][x]=c

def box(a,x,y,w,h,c):
    for yy in range(y,y+h):
        for xx in range(x,x+w): put(a,xx,yy,c)

def star(a,x,y,c):
    for dx,dy in [(0,0),(1,0),(-1,0),(0,1),(0,-1)]: put(a,x+dx,y+dy,c)

def store(name,a): ART[name]=a

def png(path,a):
    def chunk(k,d): return struct.pack('>I',len(d))+k+d+struct.pack('>I',zlib.crc32(k+d))
    raw=b''.join(b'\0'+b''.join(bytes(p) for p in row) for row in a)
    path.parent.mkdir(parents=True,exist_ok=True)
    path.write_bytes(b'\x89PNG\r\n\x1a\n'+chunk(b'IHDR',struct.pack('>IIBBBBB',len(a[0]),len(a),8,6,0,0,0))+chunk(b'IDAT',zlib.compress(raw,9))+chunk(b'IEND',b''))

def ramp(a, stops):
    colors=list(map(rgba,stops))
    for y,row in enumerate(a):
        q=y*(len(colors)-1)/max(1,len(a)-1); i=int(q)
        for x in range(len(row)): row[x]=colors[min(i+(BAYER[y%4][x%4]<16*(q-i)),len(colors)-1)]

rng=Random(8071)
a=image(288,38); ramp(a, ['101731','202650','40345f','774866','b27068'])
for _ in range(38): put(a,rng.randrange(288),rng.randrange(1,26),rgba('9b8cbd'))
for x,y in [(56,9),(154,4),(205,12),(238,7)]: star(a,x,y,rgba('e2b9bb'))
for y in range(1,14):
 for x in range(1,14):
    if hypot(x-7,y-7)<5.8 and hypot(x-9,y-5)>4.8: put(a,251+x,y+1,rgba('ffdca3'))
for x in range(288):
    high=29+int(3*sin(x/20)+3*sin(x/44)); low=34+int(3*sin(x/32+1));
    box(a,x,high,1,38-high,rgba('323459')); box(a,x,low,1,38-low,rgba('1a2345'))
store('trail_header',a)
a=image(288,38)
for x in range(29,229,6): put(a,x,35-int(2*sin(x/23)),rgba('ffffff'))
box(a,233,26,1,9,rgba('96a0af'));box(a,229,25,9,3,rgba('ffffff'));put(a,238,26,rgba('ffffff'));store('trail_path',a)
for i in range(4):
 a=image(24,30)
 for y in range(30):
  for x in range(24):
   d=hypot(x-13,y-15)
   if d<10+(i%2): put(a,x,y,(242,178,76,22 if d>7 else 55 if d>4 else 108))
 box(a,2,4,2,25,rgba('0e1429'));box(a,2,4,13,2,rgba('4e3f50'));box(a,13,5,1,5,rgba('f2b24c'))
 box(a,9,10,9,10,rgba('0e1429'));box(a,10,11,7,8,rgba('f2b24c'));box(a,11,12,5,6,rgba('a65c46'))
 box(a,12,14-i%2,3,4+i%2,rgba('ffd478'));put(a,13,15,rgba('ffffff'))
 store(f'trail_lantern_{i}',a)
for kind,colors in {'overworld':['323c68','51547c','b7796e','ffc281'], 'nether':['2c1837','45203c','6b2a42','d45e46'], 'end':['1e1a3c','2d2148','49315e','655473'], 'neutral':['242b50','303757','4a4a68','696079']}.items():
 a=image(128,23); ramp(a,colors)
 for x in range(128):
  y=16+int(sin(x/12)*3+sin(x/31)*2)
  if kind=='overworld':
   for yy in range(6,17):
    if hypot(x-92,yy-13)<6: put(a,x,yy,rgba('ffe5a4'))
   box(a,x,y,1,23-y,rgba('31565c'));box(a,x,y+3,1,20-y,rgba('203d4d'))
  elif kind=='nether':
   box(a,x,0,1,max(2,4+int(sin(x/5)*4)),rgba('24162d'));box(a,x,20+int(sin(x/6)*2),1,5,rgba('ff8e54'))
  elif kind=='end':
   if 31<x<117:box(a,x,14+int(sin(x/9)),1,max(1,8-int(abs(x-75)/9)),rgba('a58e9a'))
  else:box(a,x,y,1,23-y,rgba('282d50'))
 if kind=='overworld':
  for x,y in [(27,16),(57,14),(111,16)]:
   for k in range(5):box(a,x-k//2,y-7+k,k//2*2+1,1,rgba('182d42'))
 if kind=='nether':
  for x,h in [(42,12),(70,15),(106,11)]:
   box(a,x,0,7,h-3,rgba('24162d'));box(a,x+1,h-3,5,3,rgba('24162d'));put(a,x+3,h,rgba('24162d'))
 if kind=='end':
  for x in [64,96]:box(a,x,6-(x%3),3,10,rgba('1a1832'))
 if kind in ('nether','end'):
  for _ in range(14):put(a,rng.randrange(25,128),rng.randrange(3,17),rgba('e16b62' if kind=='nether' else 'b59ac3'))
 # Five alpha steps; shade fades to transparent on the left.
 for y,row in enumerate(a):
  for x,p in enumerate(row):
   amount=min(16,max(0,(x-4)//4)); row[x]=(*p[:3],151) if BAYER[y%4][x%4]<amount else CLEAR
 store('trail_scene_'+kind,a)
for i in range(8):
 a=image(9,9); angle=i*pi/4; dx,dy=sin(angle),-cos(angle)
 for x in range(9):
  for y in range(9):
   u=(x-4)*dx+(y-4)*dy;v=abs((x-4)*dy-(y-4)*dx)
   if (-3.4<=u<=0 and v<=0.75) or (0<=u<=3.5 and v<=3.5-u):put(a,x,y,rgba('ffffff'))
 store(f'trail_arrow_{i}',a)
for on in ('off','on'):
 a=image(9,9); mask=('....#....','....#....','...###...','#########','.#######.','..#####..','..##.##..','..#...#..','.........')
 for y,row in enumerate(mask):
  for x,v in enumerate(row):
   if v=='#' and (on=='on' or any(not (0<=x+dx<9 and 0<=y+dy<9) or mask[y+dy][x+dx]!='#' for dx,dy in [(1,0),(-1,0),(0,1),(0,-1)])):put(a,x,y,rgba('ffffff'))
 store('trail_star_'+on,a)
a=image(24,23);box(a,3,4,18,18,rgba('ffffff'));box(a,4,5,16,16,rgba('0b1130'));box(a,8,2,8,2,rgba('ffffff'));box(a,11,0,2,2,rgba('96a0af'));store('trail_well',a)
a=image(26,24)
for y in range(24):
 for x in range(26):
  d=hypot(x-12.5,y-11.5); alpha=next((v for rad,v in [(4,133),(6,102),(8,67),(10,38),(12,17)] if d<rad),0)
  if alpha:put(a,x,y,(255,255,255,alpha))
store('trail_glow',a)
a=image(64,40);ramp(a,['101731','242850','3b3755']);
for _ in range(20):put(a,rng.randrange(64),rng.randrange(24),rgba('9b8cbd'))
for x in range(64):box(a,x,30+int(sin(x/7)*2),1,12,rgba('1a2447'))
for k in range(15):box(a,25-k,17+k,2*k+1,1,rgba('99636a'));box(a,25,17+k,k+1,1,rgba('c18775'))
box(a,23,28,4,4,rgba('281f3d'));box(a,40,30,12,2,rgba('634758'));box(a,55,23,1,10,rgba('4e3f50'));box(a,54,24,3,4,rgba('ffd478'))
store('trail_camp',a)
for i in range(4):
 a=image(9,9);box(a,2,6,5,2,rgba('ff6b78'));box(a,3,3-i%2,3,4+i%2,rgba('f2b24c'));box(a,4,5,2,2,rgba('ffd478'));put(a,6-i%2,1+i%2,rgba('f2b24c'));store(f'trail_flame_{i}',a)
patterns={'add':['..#..','..#..','#####','..#..','..#..'],'edit':['...##','..###','.###.','###..','##...'],'track':['#####','#.###','#.##.','#....','#....'],'eye':['.###.','#...#','#.#.#','#...#','.###.'],'delete':['#####','.#.#.','.#.#.','.#.#.','.###.'],'mute':['..#.#','.##.#','###..','.##.#','..#.#'],'close':['#...#','.#.#.','..#..','.#.#.','#...#'],'scope':['#####','.###.','..#..','..#..','..#..'],'sort':['.#.#.','###.#','.#.##','.#.##','.#.#.'],'search':['.##..','#..#.','#..#.','.###.','....#']}
for name,rows in patterns.items():
 a=image(9,9)
 for y,row in enumerate(rows):
  for x,p in enumerate(row):
   if p=='#':put(a,x+2,y+2,rgba('ffffff'))
 store('trail_act_'+name,a)
# Native button backgrounds remain scalable and retain the engine's keyboard/touch routing.
button_colors={'add':'7ee787','edit':'f2b24c','track':'ed91b0','eye':'74c0ff','delete':'ff6b78','mute':'97a6d6', 'close':'ffffff','scope':'74c0ff','sort':'f2b24c','plain':'97a6d6'}
for name,color in button_colors.items():
 for suffix,base,edge in [('', '1e2b55','3a4a86'),('_focus','304374','748ace'),('_disabled','151e40','26345d')]:
  a=image(64,17,rgba(base));box(a,0,0,64,1,rgba(edge));box(a,0,16,64,1,rgba('070a18'));box(a,4,14,56,1,rgba(color if suffix!='_disabled' else '3a4a86'))
  if name!='plain':
   for y,row in enumerate(ART['trail_act_'+name]):
    for x,p in enumerate(row):
     if p[3]:put(a,5+x,4+y,rgba(color if suffix!='_disabled' else '97a6d6'))
  store('trail_btn_'+name+suffix,a)
a=image(12,12)
for y in range(12):
 for x in range(12):
  d=hypot(x-5.5,y-5.5)
  if d<5.5:put(a,x,y,rgba('ffffff' if hypot(x-4,y-4)<2.7 else 'd6dce4' if d<4.5 else '96a0af'))
store('trail_orb',a)
for name,a in ART.items():
 assert len({p for row in a for p in row})<=16,name
 png(OUT/(name+'.png'),a)
# Pack a contact sheet in three columns at sixfold nearest-neighbor scale.
lines=[]
for name in ('trail_header','trail_path'): lines.append([name])
lines.extend([list(ART)[i:i+3] for i in range(2,len(ART),3)])
w=430; h=sum(max(len(ART[n]) for n in names)+5 for names in lines)+3
sheet=image(w,h,rgba('11182d')); y=3
for names in lines:
 x=4
 for name in names:
  a=ART[name]
  for yy,row in enumerate(a):
   for xx,(r,g,b,alpha) in enumerate(row):
    bg=sheet[y+yy][x+xx];put(sheet,x+xx,y+yy,tuple((v*alpha+q*(255-alpha))//255 for v,q in zip((r,g,b),bg[:3]))+(255,))
  x+=len(a[0])+8
 y+=max(len(ART[n]) for n in names)+5
png(ROOT/'dist/ART_PREVIEW.png',[list(p for p in row for _ in range(6)) for row in sheet for _ in range(6)])
