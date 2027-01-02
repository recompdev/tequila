"""sheet.py <run> <out.jpg> <name> ...: per shot the whole picture and a 1:1 zoom of the car and the road ahead"""
import sys
import tools
from PIL import Image
r,o,*n=sys.argv[1:]
O=Image.new('RGB',(1720,500*len(n)))
for i,x in enumerate(n):
    p=Image.open(tools.DATA/'play'/r/'shots'/f'{x}.png').convert('RGB'); w,h=p.size
    O.paste(p.resize((888,500)),(0,500*i)); O.paste(p.crop((w//2-416,h//2-190,w//2+416,h//2+310)),(888,500*i))
O.save(o,quality=90)
