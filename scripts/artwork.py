"""Build private, offline Kara artwork from public metadata only (no video frames)."""
import csv,sys,json,os,time,re,collections,urllib.request,urllib.parse,urllib.error,unicodedata
from pathlib import Path
import hashlib,msvcrt,concurrent.futures as futures
from PIL import Image
from io import BytesIO
from opencc import OpenCC
from functools import lru_cache
root,plan,ffmpeg,status=map(Path,sys.argv[1:5])
cache=root/'.kara-art'
cache.mkdir(exist_ok=True)
lock=(cache/'lock').open('a+b')
try:msvcrt.locking(lock.fileno(),msvcrt.LK_NBLCK,1)
except OSError:sys.exit(0)
def read(p,default):
 try:return json.loads(p.read_text('utf8'))
 except (ValueError,OSError):return default
def write(p,data):
 tmp=p.with_suffix(p.suffix+'.new')
 tmp.write_text(data if isinstance(data,str) else json.dumps(data,ensure_ascii=False,separators=(',',':')),'utf8')
 for i in range(6):
  try:tmp.replace(p);return
  except PermissionError:time.sleep(.1)
 raise IOError(str(p))
convert=OpenCC('t2s')
@lru_cache(80000)
def norm(x):return ''.join(c for c in convert.convert(unicodedata.normalize('NFKC',x)).casefold() if c.isalnum())
@lru_cache(40000)
def canonical(x):return re.sub(r'[.\s]+','',convert.convert(unicodedata.normalize('NFKC',x)).casefold())
def names(x):return tuple(sorted(canonical(a) for a in re.split(r'[_、]',x) if canonical(a)))
def title(x):
 x=convert.convert(unicodedata.normalize('NFKC',x))
 live=bool(re.search('现场|演唱会|live',x,re.I))
 return norm(re.sub(r'[\(\[【〖](?:演唱会|现场|live|mtv|mv|原版|怀旧歌|高清|国语|粤语|ktv)[\)\]】〗]', '',x,flags=re.I)),live
rows=collections.defaultdict(list)
paths={}
keys={}
counts=collections.Counter()
for r in csv.DictReader(plan.open(encoding='utf-8-sig')):
 fn=r['網盤路徑'].split('/')[-1]
 artist=fn.split('-',1)[0].strip().replace('_','、')
 paths[fn]=(root if r['本機狀態'] else root/r['批次']/r['語言'])/fn
 rows[artist].append(fn)
 keys[fn]=title(r['歌名']),names(artist)
for a,group in rows.items():
 counts[a]=sum(paths[f].exists() for f in group)
data=read(cache/'index.json',{'songs':{},'artists':{}})
songs,artists=data['songs'],data['artists']
studio=cache/'studio-A'
def portraits():
 return {k:v for k,v in read(studio/'portraits.json',{}).items() if isinstance(v,str) and re.fullmatch('[a-f0-9]{32}',v) and (cache/(v+'.png')).is_file()}
for name,old in read(studio/'originals.json',{}).items():
 if old:artists[name]=old
 else:artists.pop(name,None)

sources=read(cache/'sources.json',{})
songs=data['songs']={k:v for k,v in songs.items() if re.fullmatch('[a-f0-9]{32}',v) and sources.get(k,{}).get('songId')}
checked=read(cache/'checked-v3.json',{})
errors=collections.Counter()
def digest(x):return hashlib.sha256(x.encode()).hexdigest()[:32]
def image(url):
 url=url.replace('http://','https://')
 if not re.match(r'^https://p\d+\.music\.126\.net/',url) or '5639395138885805.jpg' in url:return
 ident=digest(url.split('.net/')[-1])
 dest=cache/(ident+'.jpg')
 if any((cache/(ident+ext)).exists() for ext in ('.jpg','.png','.webp')):return ident
 if not dest.exists():
  with urllib.request.urlopen(url.split('?')[0]+'?param=400y400',timeout=10) as r:b=r.read(4000000)
  with Image.open(BytesIO(b)) as im:
   if im.format not in ('JPEG','PNG','WEBP') or min(im.size)<80 or max(im.size)>3000:return
   dest=dest.with_suffix({'PNG':'.png','JPEG':'.jpg','WEBP':'.webp'}[im.format])
   im.verify()
  temp=dest.with_suffix('.part')
  temp.write_bytes(b);temp.replace(dest)
 return ident
last=0
def search(what,q,offset=0):
 global last
 time.sleep(max(0,last+1.15-time.monotonic()))
 last=time.monotonic()
 url='https://music.163.com/api/cloudsearch/pc?'+urllib.parse.urlencode(dict(s=q,type=what,limit=100 if what==1 else 8,offset=offset))
 with urllib.request.urlopen(url,timeout=10) as resp:r=json.load(resp)
 if r.get('code')!=200:raise ValueError(str(r.get('code')))
 return r.get('result') or {}
pool=futures.ThreadPoolExecutor(4)
def process(a):
 group=rows[a]
 people=names(a)
 if not people:return
 jobs={}
 def add(url,kind,key,info):
  if not url:return
  if url not in jobs:jobs[url]=(pool.submit(image,url),[])
  jobs[url][1].append((kind,key,info))
 if len(people)==1 and a not in artists:
  candidates=search(100,a).get('artists') or []
  exact=[s for s in candidates if canonical(s['name'])==people[0]]
  strict=[s for s in exact if s['name'].casefold()==a.casefold()]
  if len(strict)==1:exact=strict
  if len(exact)==1:
   s=exact[0]
   add(s.get('img1v1Url') or s.get('picUrl'),'artists',a,{'artist':a,'artistId':s['id']})
 remaining={keys[f]:f for f in group if f not in songs}
 q=a.replace('、',' ')
 if len(group)==1:q+=' '+group[0].split('-',1)[-1].split('-')[0].split('(')[0]
 if remaining:
  for offset in range(0, min(500,max(100,len(group)*3)),100):
   found=search(1,q,offset)
   for s in found.get('songs') or []:
    key=title(s['name']),tuple(sorted(canonical(v['name']) for v in s.get('ar',[])))
    if key not in remaining:continue
    album=s.get('al') or {}
    if album.get('picUrl'):
     fn=remaining.pop(key)
     add(album['picUrl'],'songs',fn,{'artist':a,'title':s['name'],'album':album.get('name'),'songId':s['id']})
   if not remaining or offset+100>=found.get('songCount',0):break
 for url,(job,items) in jobs.items():
  try:ident=job.result()
  except Exception as e:errors['image '+str(e)[:60]]+=1;continue
  if not ident:continue
  for kind,k,info in items:
   data[kind][k]=ident
   sources[k]={'image':url,**info}
def report(state):
 snapshot=songs.copy()
 overrides=portraits()
 if overrides:
  originals=read(studio/'originals.json',{})
  for name in overrides:originals.setdefault(name,artists.get(name))
  write(studio/'originals.json',originals)
 write(cache/'sources.json',sources)
 write(cache/'index.json',{'songs':snapshot,'artists':{**artists,**overrides}})
 write(cache/'checked-v3.json',checked)
 write(status,'Kara 圖庫　'+time.strftime('%Y-%m-%d %H:%M:%S')+'　'+state+'\n計劃曲目 %d　專輯圖 %d　待補 %d　MV 畫面 0\n'%(len(paths),len(snapshot),len(paths)-len(snapshot))+'快取位置 '+str(cache)+'\n'+str(errors.most_common(4)))
report('執行中')
lastsave=time.time()
for a in sorted(rows,key=lambda a:(-min(counts[a],12),-len(rows[a]))):
 if a in checked:continue
 try:
  process(a)
  checked[a]=int(time.time())
 except Exception as e:
  errors[str(e)[:70]]+=1
  report('等候重試')
  time.sleep(90 if getattr(e,'code',0) in (403,429,412) else 5)
 if time.time()-lastsave>5:
  report('執行中');lastsave=time.time()
report('本輪完成')
