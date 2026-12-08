# Assembles the recorded frames into an animated WebP.
# Usage: build.py <speed> <fps> <width> <quality> <out.webp> [frames dir, default %TEMP%\\devres-demo]
import json, os, sys, tempfile
from PIL import Image
D = sys.argv[6] if len(sys.argv) > 6 else os.path.join(tempfile.gettempdir(), 'devres-demo')
speed, fps, width, q, out = float(sys.argv[1]), int(sys.argv[2]), int(sys.argv[3]), int(sys.argv[4]), sys.argv[5]
fr=json.load(open(f'{D}/frames.json')); t0=fr[0]['t']+0.6; end=fr[-1]['t']
imgs=[]; j=0; t=t0
while t<=end:
    while j+1<len(fr) and fr[j+1]['t']<=t: j+=1
    im=Image.open(f"{D}/frames/{fr[j]['f']}").convert('RGB')
    if width!=im.width: im=im.resize((width, round(im.height*width/im.width)), Image.LANCZOS)
    imgs.append(im); t+=speed/fps
# hold the last frame
imgs += [imgs[-1]]*fps
imgs[0].save(out, save_all=True, append_images=imgs[1:], duration=round(1000/fps), loop=0, quality=q, method=4)
print(len(imgs), 'frames', round(len(imgs)/fps,1),'s', round(os.path.getsize(out)/1e6,2),'MB')
