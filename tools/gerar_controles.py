"""Gera o pacote de ilustrações e as posições dos destaques do Fliperama."""
from functools import lru_cache
from io import BytesIO
import json
from pathlib import Path
from zipfile import ZipFile, ZipInfo, ZIP_DEFLATED

from PIL import Image, ImageColor, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parents[1]
W, H, SCALE = 900, 540, 2
RETRO = {name: i for i, name in enumerate(
    "B Y Select Start Up Down Left Right A X L R L2 R2 L3 R3 CUp CDown CLeft CRight 0 1 2 3 4 5 6 7 8 9 * # LSUp LSDown LSLeft LSRight".split()
)}
SLATE = "#5a606d"
GREEN = "#359764"
YELLOW = "#e8bf44"


def rgb(color):
    return ImageColor.getrgb(color) if isinstance(color, str) else color


def shade(color, amount):
    return tuple(max(0, min(255, c + amount)) for c in rgb(color))


def px(box):
    return tuple(round(v * SCALE) for v in box)


@lru_cache(maxsize=256)
def font(size, bold=True):
    return ImageFont.truetype(
        str(ROOT / "assets" / ("Inter-Bold.ttf" if bold else "Inter-Regular.ttf")),
        round(size * SCALE),
    )


class Art:
    def __init__(self):
        self.image = Image.new("RGBA", (W*SCALE, H*SCALE))
        self.d = ImageDraw.Draw(self.image)
        self.buttons = []

    def text(self, x, y, label, size=20, color="#faf8fa", bold=True):
        self.d.text(px((x, y)), label, font=font(size, bold), fill=color, anchor="mm")

    def rect(self, box, color, radius=6, edge=None, width=1):
        self.d.rounded_rectangle(px(box), round(radius*SCALE), fill=color,
                                 outline=edge, width=round(width*SCALE))

    def line(self, coords, color, width=2):
        self.d.line(px(coords), fill=color, width=round(width*SCALE))

    def plastic(self, color, *, box, radius):
        mask = Image.new("L", self.image.size)
        painter = ImageDraw.Draw(mask)
        painter.rounded_rectangle(px(box), round(radius*SCALE), fill=255)
        left, top, right, bottom = mask.getbbox()
        height = bottom - top
        edge = Image.new("RGBA", self.image.size, shade(color, -39))
        offset = Image.new("L", self.image.size)
        offset.paste(mask, (0, 6*SCALE))
        self.image.paste(edge, (0, 0), offset)
        self.image.paste(edge, (0, 0), mask)
        inset = mask.resize((right-left-8*SCALE, height-8*SCALE), Image.Resampling.LANCZOS,
                            (left, top, right, bottom))
        gradient = Image.new("RGB", (1, inset.height))
        gradient.putdata([shade(color, round(23 - 41*i/max(inset.height-1, 1)))
                          for i in range(inset.height)])
        self.image.paste(gradient.resize(inset.size), (left+4*SCALE, top+3*SCALE), inset)

    def mark(self, x, y, w, h, key, name, tag, shape="round"):
        self.buttons.append((RETRO[key], name, x, y, w, h, *tag, shape))

    def small(self, x, y, label, key, *, width, tag, name):
        height = 23
        bounds = (x-width/2,y-height/2,x+width/2,y+height/2)
        self.rect((bounds[0],bounds[1]+3,bounds[2],bounds[3]+3),shade(SLATE,-31),8)
        self.rect(bounds,SLATE,8,shade(SLATE,21))
        self.text(x,y-1,label,min(12,(width-7)/(.68*len(label))),"#faf8fa")
        self.mark(x,y,width,height,key,name,tag)

    def label(self, title, x=450, y=176, color="#d5d6dd", size=19):
        self.text(x,y,title,size,color)

    def png(self):
        result = BytesIO()
        self.image.resize((W,H), Image.Resampling.LANCZOS).save(result, "PNG", optimize=True)
        return result.getvalue()


def keyboard(model):
    a = Art()
    amiga = model.startswith("amiga")
    msx = model.startswith("msx")
    if amiga:
        shell = "#cfc6b2" if model == "amiga500" else "#e0d9c8"
        panel, cap, mod = "#918a80", "#ede5d6", "#b3ada2"
    elif msx:
        shell = "#46454e" if model == "msx1" else "#756f60"
        panel = "#282831" if model == "msx1" else "#443d37"
        cap, mod = ("#575965","#d1d0d4") if model == "msx1" else ("#c9bb96","#53514e")
    else:
        shell, panel, cap, mod = "#c9c1b2","#8f877e","#e5ddd1","#b8b1a6"

    def key(x, y, label, w, h, modifier=False):
        col = mod if modifier else cap
        a.rect((x,y+3,x+w,y+h+3),shade(col,-55),4)
        a.rect((x,y,x+w,y+h),shade(col,-15),4,shade(col,-18))
        a.rect((x+2,y+1,x+w-2,y+h-4),col,3,shade(col,23))
        if label:
            ink = "#272943" if sum(rgb(col)) >= 385 else "#f7f4ed"
            size = min(16 if len(label)==1 else 12, (w-6)/max(.62*len(label),.62))
            a.text(x+w/2,y+h/2-1,label,size,ink)

    def row(x,y,keys,unit):
        for item in keys:
            label,width = (item,1) if isinstance(item,str) else item
            if label is not None:
                key(x,y,label,unit*width-3,unit-3,len(label)>1)
            x+=unit*width

    def arrows(x,y,u,diamond=False):
        if diamond:
            a.rect((x-7,y-7,x+3*u+5,y+3*u+6),shade(panel,-11),10,shade(shell,18),1)
            spots = [(1,0,"▲"),(0,1,"◀"),(2,1,"▶"),(1,2,"▼")]
        else:
            spots = [(1,0,"↑"),(0,1,"←"),(1,1,"↓"),(2,1,"→")]
        for cx,cy,l in spots:
            key(x+cx*u,y+cy*u,l,u-3,u-3,True)

    if amiga:
        # A500/A1200, teclado britânico QWERTY. Del/Help e setas ficam no bloco central.
        top = {"amiga500":48,"amiga1200":83,"amigacd32":158}[model]
        a.plastic(shell,box=(35,top,865,494),radius=24)
        a.rect((56,232,852,461),panel,9,shade(shell,-55),2)
        if model == "amiga500":
            for y in range(85,164,9):
                a.line((69,y,826,y),shade(shell,-68),3)
            a.label("AMIGA 500",649,188,shade(shell,-69),25)
        elif model == "amiga1200":
            for y in range(102,157,8):
                a.line((76,y,810,y),shade(shell,-54),3)
            a.label("COMMODORE A1200",208,185,shade(shell,-86),18)
        else:
            a.label("COMMODORE AMIGA",710,179,shade(shell,-86),18)
        indicators = {"amiga500":("POWER","DRIVE"),"amiga1200":("POWER","DRIVE","HDD")}
        for i,label in enumerate(indicators.get(model, ())):
            a.rect((800,193+i*14,826,197+i*14),GREEN if i==0 else YELLOW,2,shade(shell,-85))
            a.text(773,195+i*14,label,8,shade(shell,-99))
        u=32; x=67; y=274
        key(x,239,"ESC",35,28,True)
        for i in range(10):
            key(114+i*45+(9 if i>=5 else 0),239,f"F{i+1}",40,28,True)
        row(x,y,[("~",1.35),*"1234567890","-","=","\\",("BS",1.2)],u)
        row(x,y+u,[("TAB",1.75),*"QWERTYUIOP","[","]"],u)
        row(x,y+2*u,[("CTRL",1.15),("CAPS",1.00),*"ASDFGHJKL",";","'","#"],u)
        # Tecla Return em L, ocupando duas fileiras no Amiga real.
        def return_points(inset, drop):
            return [(527+inset,y+u+inset+drop),(566-inset,y+u+inset+drop),
                    (566-inset,y+3*u-3-inset+drop),(528+inset,y+3*u-3-inset+drop),
                    (528+inset,y+2*u+inset+drop),(512+inset,y+2*u+inset+drop),
                    (512+inset,y+2*u+8+drop),(527+inset,y+2*u+8+drop)]
        a.d.polygon([px(pt) for pt in return_points(0,3)],fill=shade(mod,-55))
        a.d.polygon([px(pt) for pt in return_points(0,0)],fill=shade(mod,-20))
        a.d.polygon([px(pt) for pt in return_points(2,0)],fill=mod)
        a.text(546,y+2*u+12,"↵",14,"#272943")
        shift = [("SHIFT",2.6)] if model=="amiga500" else [("SHIFT",1.6),"<>"]
        row(x,y+3*u,[*shift,*"ZXCVBNM",",",".","/",("SHIFT",2.65)],u)
        row(x+21,y+4*u,[("ALT",1.25),("A",1.15),("",9.0),("A",1.15),("ALT",1.25)],u)
        row(594,y,[("DEL",1.35),("HELP",1.35)],u)
        arrows(587,y+2*u,u)
        nx=710
        for i,keys in enumerate([["(",")","/","*"],["7","8","9","-"],["4","5","6","+"],["1","2","3"],[("0",2),"."]]):
            row(nx,y+i*u,keys,u)
        key(nx+3*u,y+3*u,"ENTER",u-3,u*2-3,True)
        return a

    if msx:
        first=model=="msx1"
        a.plastic(shell,box=(37,47,864,482),radius=24)
        a.rect((53,223,849,458),panel,11,shade(shell,-25),2)
        if first:
            a.rect((45,56,855,217),"#35343e",15,"#62616a",2)
            a.rect((549,161,787,203),"#30313b",6,"#20212b",2)
            a.label("SONY",122,85,"#e0dfe6",25)
            a.label("HIT BIT",154,183,"#e0dfe6",23)
            a.label("MSX  ·  HB-75P",419,180,"#d0ccd5",16)
        else:
            a.plastic("#343740",box=(100,62,813,210),radius=17)
            for i in range(9):
                a.line((148+i*9,76,135+i*9,154),"#1e222c",4)
            a.rect((334,158,579,194),"#2a2b33",7,"#151620",2)
            a.label("PHILIPS",730,159,"#d6dae6",22)
            a.label("MSX2  ·  VG-8235",701,107,"#d6dae6",16)
        u=38; x=76; y=273
        for i in range(5):
            key(x+i*58,236,f"F{i+1} / F{i+6}",53,24,True)
        special=["HOME","STOP","INS","DEL","RESET"] if first else ["SELECT","STOP","CLR HOME","INS","DEL"]
        for i,label in enumerate(special):
            key(409+i*50,236,label,47,24,True)
        row(x,y,["ESC",*"1234567890","-","=","\\",("BS",1.45)],u)
        row(x,y+u,[("TAB",1.65),*"QWERTYUIOP","[","]"],u)
        row(x,y+2*u,[("CTRL",1.80),*"ASDFGHJKL",";","'","~"],u)
        key(607,y+u,"RETURN",54,2*u-3,True)
        row(x,y+3*u,[("SHIFT",2.35),*"ZXCVBNM",",",".","/",("SHIFT",2.05),"^"],u)
        bottom=[("CAP",1),("CODE",1.05),("",8.35),("CODE",1),("GRAPH",1.2),("SELECT",1.35)] if first else [
            ("CAP",1),("GRAPH",1.35),("",9.2),("CODE",1.35)]
        row(x+54,y+4*u,bottom,u)
        arrows(704,302,43,diamond=True)
        return a

    a.plastic(shell,box=(38,128,862,439),radius=20)
    a.rect((52,178,848,419),panel,13,shade(shell,-45),2)
    a.label("TECLADO PC",148,152,shade(shell,-86),21)
    u=33; x=66; y=232
    key(x,190,"ESC",35,29,True)
    for i in range(12):
        key(133+i*33+(i//4)*11,190,f"F{i+1}",30,29,True)
    row(x,y,["~",*"1234567890","-","=",("BS",2)],u)
    row(x,y+u,[("TAB",1.5),*"QWERTYUIOP","[","]",("\\",1.5)],u)
    row(x,y+2*u,[("CAPS",1.75),*"ASDFGHJKL",";","'",("ENTER",2.25)],u)
    row(x,y+3*u,[("SHIFT",2.25),*"ZXCVBNM",",",".","/",("SHIFT",2.75)],u)
    row(x,y+4*u,[("CTRL",1.5),(None,1),("ALT",1.5),("",7),("ALT",1.5),(None,1),("CTRL",1.5)],u)
    row(571,190,["PRT SC","SCROLL","PAUSE"],u)
    for i,label in enumerate(("NUM","CAPS","SCROLL")):
        a.text(713+i*42,193,label,8,"#dbd9cf")
        a.rect((706+i*42,206,720+i*42,209),"#786a53",2)
    row(571,y,["INS","HOME","PGUP"],u)
    row(571,y+u,["DEL","END","PGDN"],u)
    arrows(571,y+3*u,u)
    nx=693
    for i,keys in enumerate([["NUM","/","*","-"],["7","8","9"],["4","5","6"],["1","2","3"],[("0",2),"."]]):
        row(nx,y+i*u,keys,u)
    key(nx+3*u,y+u,"+",u-3,u*2-3)
    key(nx+3*u,y+3*u,"ENTER",u-3,u*2-3,True)
    return a


KEYBOARDS = {
    "amiga500": "https://bigbookofamigahardware.com/bboah/product.aspx?id=8",
    "amiga1200": "https://bigbookofamigahardware.com/bboah/product.aspx?id=13",
    "amigacd32": "https://bboah.claunia.com/a4000.html",
    "msx1": "https://generation-msx.nl/hardware/sony/hb-75p/1227",
    "msx2": "https://retroordenadoresorty.blogspot.com/2020/05/ordenador-philips-vg-8235-version-vg.html",
    "dos": "https://commons.wikimedia.org/wiki/File:IBM_Model_M_keyboard_(US_layout_with_101_keys).jpg",
}



# Coordenadas medidas sobre a ilustração, depois de compará-la com o aparelho real.
# Botões fora da vista são identificados ao lado da carcaça, como no manual.
SEGA_GENESIS = ("megadrive", "sega32x", "segacd")
QUICKSHOT_MODELS = ("amiga500", "amiga1200", "msx1", "msx2")
REVIEWS = {
    "zeebo": "https://www.tripleoxygen.net/wiki/console/zeebo/acessorios#z-pad",
    'pcengine': 'https://retromagaz.com/product/geimpad-drotovii-nec-pc-engine-pi-pd001-white-12m-bu',
    'pcenginecd': 'https://commons.wikimedia.org/wiki/File:NEC-TurboDuo-Controller-Flat-Top.jpg',
    'supergrafx': 'https://commons.wikimedia.org/wiki/File:NEC-PC-Engine-SuperGrafx-Controller.jpg',
    'saturn': 'https://www.dkoldies.com/original-sega-saturn-controller-hss0101-import/',
    'fbneo': 'https://support.focusattack.com/hc/en-us/articles/360003365432-Replacing-American-levers-pushbuttons-on-a-Big-Blue-cabinet',

    'neogeo': 'https://commons.wikimedia.org/wiki/File:Neo-Geo-AES-Controller-FL.jpg',
    'neogeocd': 'https://commons.wikimedia.org/wiki/File:Neo-Geo-CD-Controller-FL.jpg',
    'ps2': 'https://www.konsolenkost.de/playstation-2-original-sony-dualshock-2-controller-schwarz-schp-10010-top-zustand-gebraucht_9067506_126008/',
    'psp': 'https://www.pawnamerica.com/Product/Id/455111',

    'nes': 'https://commons.wikimedia.org/wiki/File:NES-Controller-Flat.jpg',
    'snes': 'https://commons.wikimedia.org/wiki/File:Super-Famicom-Controller.jpg',
    'megadrive': 'https://www.ebay.com/itm/387346800946',
    '3do': 'https://3dodev.com/_media/documentation/manuals/panasonic_fz-1_-_operating_manual_eu.pdf',
    'psx': 'https://inspirevideogames.co.uk/products/official-sony-dualshock-light-grey-white-ps1-playstation-controller-scph-1200',
    'dos': 'https://allegrolokalnie.pl/oferta/joystick-quickshot-qs172-raider-5-analog-pc',

    "jaguar": "https://commons.wikimedia.org/wiki/File:Atari-Jaguar-Controller-Flat.jpg",
    "mastersystem": "https://commons.wikimedia.org/wiki/File:Sega-Master-System-Controllers.jpg",

    'atari2600': 'https://commons.wikimedia.org/wiki/File:Atari-2600-Joystick.jpg',
    'dreamcast': 'https://commons.wikimedia.org/wiki/File:Sega-Dreamcast-Controller-wVMU-FL.jpg',
    'gamegear': 'https://commons.wikimedia.org/wiki/File:Game-Gear-Handheld.jpg',
    'gamecube': 'https://csassets.nintendo.com/noaext/image/private/t_KA_PDF/gcn101_manual_english?_a=DATAg1AAZAA0#page=6',
    'cdi': 'https://icdia.co.uk/accesories/pointing.html',
    'ngp': 'https://db.hfsplay.fr/files/2018/10/06/d712fdf1-44f8-4832-9ff8-2bdffe5ae48f.pdf#page=3',
    'ngpc': 'https://manuals.plus/m/20e4f09a79a89a6534cd9ea4222dc8dc9a4c22101002c44aaaac667f57370dfe.pdf#page=3',
    'gb': 'https://commons.wikimedia.org/wiki/File:Game-Boy-Original.jpg',
    'gbc': 'https://commons.wikimedia.org/wiki/File:Game-Boy-Color-Purple.jpg',
    'gba': 'https://www.nintendo.com/eu/media/downloads/support_1/game_boy_advance_4/GBA_Manual_UK_DE_FR.pdf',

    "n64": "https://www.nintendo.com/en-gb/Hardware/Nintendo-History/Nintendo-64/Nintendo-64-625959.html",
    "xbox": "https://nostarch.com/download/samples/GameConsole2nd_samplechapter.pdf#page=23",
    "xbox360": "imagem de referência do controle com fio/sem fio do Xbox 360, enviada para o projeto em 2027-01-01",
    "amigacd32": "https://commons.wikimedia.org/wiki/File:Amiga-CD32-Controller-Flat.jpg",
}


REVIEWS.update(dict.fromkeys(QUICKSHOT_MODELS, "https://www.generation-msx.nl/hardware/quickshot/qs-128f/media/1061/"))
REVIEWS.update(dict.fromkeys(SEGA_GENESIS, REVIEWS["megadrive"]))


def from_reference(model):
    basename = {"sega32x": "megadrive", "segacd": "megadrive"}.get(model, model)
    if model in QUICKSHOT_MODELS:
        basename = "quickshot"
    source = Image.open(ROOT / "assets" / "modelos" / f"{basename}.png").convert("RGBA")
    x0,y0,x1,y1 = source.getchannel("A").point(lambda v: 255 if v >= 125 else 0).getbbox()
    y0 = max(y0, {"snes": 87, "3do": 138}.get(model, 0))
    scale = min(756/(x1-x0), 431/(y1-y0))
    left,top = (W-(x1-x0)*scale)/2, (H-(y1-y0)*scale)/2
    art = Art()
    layer = source.crop((x0,y0,x1,y1)).resize(
        px(((x1-x0)*scale,(y1-y0)*scale)), Image.Resampling.LANCZOS
    )
    art.image.alpha_composite(layer, px((left,top)))

    def at(x,y):
        return left+(x-x0)*scale, top+(y-y0)*scale

    def button(x,y,w,h,key,name,tag,*,circle=False,legend="",legend_xy=None,ink="#f6f6f4",font_size=14):
        cx,cy = at(x,y)
        if legend:
            lx,ly = at(*legend_xy) if legend_xy else (cx,cy)
            art.text(lx,ly,legend,font_size,ink)
        art.mark(cx,cy,w*scale,h*scale,key,name,tag, "circle" if circle else "round")

    def dpad(coords, width=48, height=44):
        for (x,y),key,name,tag in zip(coords,("Up","Down","Left","Right"),("Cima","Baixo","Esquerda","Direita"),
                                     ((0,-28),(0,30),(-42,0),(40,0))):
            button(x,y,width,height,key,f"Direcional · {name}",tag)

    def hidden(x,y,w,legend,key,name,tag):
        art.small(x,y,legend,key,width=w,tag=tag,name=name)

    if model == "n64":
        dpad([(336,346),(337,471),(272,411),(397,411)],73,71)
        button(339,199,159,43,"L","Botão L",(0,-33),legend="L",legend_xy=(347,191),font_size=14)
        button(973,198,159,43,"R","Botão R",(0,-33),legend="R",legend_xy=(964,191),font_size=14)
        button(656,422,93,93,"Start","Start",(0,-36),circle=True,legend="START",font_size=11)
        button(863,431,92,92,"Y","Botão B",(-47,-1),circle=True)
        button(942,506,95,95,"B","Botão A",(0,43),circle=True)
        for x,y,key,name,tag in [
            (1010,299,"CUp","C para cima",(43,-32)),(1011,429,"CDown","C para baixo",(39,22)),
            (948,363,"CLeft","C para a esquerda",(-36,-26)),(1077,363,"CRight","C para a direita",(40,0)),
        ]:
            button(x,y,72,72,key,name,tag,circle=True)
        hidden(593,470,101,"Z · ATRÁS","L2","Gatilho Z (atrás)",(0,35))
    elif model == "xbox":
        dpad([(480,558),(480,695),(405,629),(553,629)],70,65)
        button(313,411,164,164,"L3","Clique do analógico esquerdo",(-54,0),circle=True)
        button(813,625,159,159,"R3","Clique do analógico direito",(0,45),circle=True)
        button(201,555,57,57,"Select","Back",(-35,0),circle=True,legend="BACK",legend_xy=(201,510),font_size=12)
        button(275,637,62,62,"Start","Start",(-44,10),circle=True,legend="START",legend_xy=(265,696),font_size=12)
        for x,y,letter,key,tag in [
            (986,307,"Y","X",(0,-37)),(900,404,"X","Y",(-36,-25)),
            (1069,405,"B","A",(44,0)),(986,491,"A","B",(-3,41))
        ]:
            button(x,y,83,83,key,f"Botão {letter}",tag,circle=True)
        button(1099,577,66,66,"R","Botão preto",(60,1),circle=True,legend="PRETO",
               legend_xy=(1117,634),font_size=12)
        button(1010,647,66,66,"L","Botão branco",(45,27),circle=True,legend="BRANCO",
               legend_xy=(995,704),font_size=12)
        hidden(292,37,105,"LT · ATRÁS","L2","Gatilho esquerdo (atrás)",(-78,0))
        hidden(609,37,105,"RT · ATRÁS","R2","Gatilho direito (atrás)",(78,0))
    elif model == "xbox360":
        dpad([(695,600),(695,800),(590,700),(800,700)],92,88)
        button(410,349,262,262,"L3","Clique do analógico esquerdo",(-60,0),circle=True)
        button(1275,697,254,254,"R3","Clique do analógico direito",(0,50),circle=True)
        button(788,378,100,80,"Select","Back",(0,-30),circle=True)
        button(1208,378,100,80,"Start","Start",(0,-30),circle=True)
        for x,y,letter,key,tag in [
            (1570,216,"Y","X",(42,-24)),(1419,364,"X","Y",(-6,-40)),
            (1724,369,"B","A",(44,0)),(1571,518,"A","B",(0,40))
        ]:
            button(x,y,132,132,key,f"Botão {letter}",tag,circle=True)
        button(498,48,170,56,"L","Botão LB",(-62,0))
        button(1492,48,170,56,"R","Botão RB",(62,0))
        hidden(298,30,105,"LT · ATRÁS","L2","Gatilho esquerdo (atrás)",(-78,0))
        hidden(600,30,105,"RT · ATRÁS","R2","Gatilho direito (atrás)",(78,0))
    elif model == "amigacd32":
        dpad([(312,256),(277,446),(202,331),(389,370)],44,44)
        button(380,47,296,40,"L","Retroceder",(0,-35),legend="◀◀",legend_xy=(385,116),font_size=18)
        button(1487,47,296,40,"R","Avançar",(0,-35),legend="▶▶",legend_xy=(1474,114),font_size=18)
        button(1161,591,224,41,"Start","Reproduzir / pausar",(0,47),legend="Ⅱ ▶",legend_xy=(1160,662),font_size=15)
        for x,y,r,key,name,tag,legend,legend_xy in [
            (1467,298,119,"Y","Verde",(-43,0),"VERDE",(1449,224)),
            (1634,253,119,"X","Amarelo",(5,-49),"AMARELO",(1634,172)),
            (1519,469,139,"B","Vermelho",(0,66),"VERMELHO",(1528,570)),
            (1680,420,119,"A","Azul",(50,15),"AZUL",(1690,504)),
        ]:
            button(x,y,r,r,key,name,tag,circle=True,legend=legend,legend_xy=legend_xy,font_size=13)


    elif model == "atari2600":
        dpad([(632,478),(632,819),(369,651),(885,651)],47,47)
        button(281,796,144,140,"B","Disparo",(-47,8),circle=True,
               legend="DISPARO",legend_xy=(304,920),font_size=13)
        hidden(310,501,142,"SELECT · NO CONSOLE","Select","Select (no console)",(-119,0))
        hidden(590,501,142,"RESET · NO CONSOLE","Start","Reset (no console)",(118,0))
    elif model == "dreamcast":
        dpad([(276,583),(276,698),(221,641),(330,641)],55,50)
        button(628,838,101,92,"Start","Start",(0,44))
        for x,y,key,name,tag in [
            (1009,397,"X","Botão Y",(1,-35)),(915,494,"Y","Botão X",(-40,0)),
            (1110,495,"A","Botão B",(49,0)),(1005,600,"B","Botão A",(10,36))
        ]:
            button(x,y,93,93,key,name,tag,circle=True)
        hidden(278,47,104,"L · ATRÁS","L2","Gatilho esquerdo (atrás)",(-73,0))
        hidden(621,47,104,"R · ATRÁS","R2","Gatilho direito (atrás)",(73,0))
    elif model == "zeebo":
        dpad([(444,261), (444,503), (314,382), (569,382)], 96, 94)
        button(886,328,207,55,"Select","Home",(0,-35))
        button(465,94,182,27,"L","ZL",(-39,-27),legend="ZL",legend_xy=(465,90),ink="#4c4b48")
        button(1312,94,182,27,"R","ZR",(40,-27),legend="ZR",legend_xy=(1312,90),ink="#4c4b48")
        for x,y,key,number,tag in [
            (1334,464,"B",1,(30,45)), (1200,353,"Y",2,(-47,-13)),
            (1334,249,"X",3,(8,-44)), (1470,354,"A",4,(47,4)),
        ]:
            button(x,y,124,124,key,f"Botão {number}",tag,circle=True)
        for x,side,keys in [
            (689,"esquerdo",("LSUp","LSDown","LSLeft","LSRight")),
            (1083,"direito",("CUp","CDown","CLeft","CRight")),
        ]:
            for key,name,dx,dy,tx,ty in zip(
                keys, ("cima","baixo","a esquerda","a direita"),
                (0,0,-65,65), (-63,65,0,0), (0,0,-48,48), (-30,34,0,0),
            ):
                button(x+dx,628+dy,68,66,key,f"Analógico {side} · {name}",(tx,ty))
    elif model == "cdi":
        dpad([(394,337), (394,526), (294,432), (490,432)], 75, 73)
        button(956,516,130,130,"A","Botão 1",(10,50),circle=True,legend="1",ink="#414343")
        button(1085,417,130,130,"B","Botão 2",(28,50),circle=True,legend="2",ink="#414343")
        button(1210,320,130,130,"X","Botões 1 + 2",(46,38),circle=True,legend="1+2",ink="#414343")
    elif model == "ngp":
        dpad([(370,311), (370,433), (310,369), (433,369)], 53, 54)
        button(1313,417,111,111,"B","Botão A",(0,41),circle=True)
        button(1457,318,111,111,"A","Botão B",(34,34),circle=True)
        button(1460,148,70,70,"Start","Option",(12,-38),circle=True)
    elif model == "ngpc":
        dpad([(258,343), (258,456), (203,400), (315,400)], 50, 51)
        button(1216,469,106,106,"B","Botão A",(0,37),circle=True,legend="A",ink="#f1fbff")
        button(1358,365,106,106,"A","Botão B",(34,31),circle=True,legend="B",ink="#f1fbff")
        button(1344,209,56,56,"Start","Option",(22,-38),circle=True)
    elif model == "gamecube":
        dpad([(433,672), (433,790), (376,734), (492,734)], 46, 45)
        button(243,192,95,40,"L2","Gatilho L",(0,-38))
        button(1042,183,87,30,"R2","Gatilho R",(25,-37))
        button(1049,222,136,29,"R","Botão Z",(74,6),legend="Z",font_size=13)
        button(640,461,60,60,"Start","Start/Pause",(0,36),circle=True)
        button(1005,461,147,147,"A","Botão A",(47,32),circle=True)
        button(868,532,91,91,"B","Botão B",(-44,10),circle=True)
        button(1140,427,80,137,"X","Botão X",(39,-23))
        button(961,328,122,70,"Y","Botão Y",(0,-35))
        for key,name,x,y,dx,dy in [
            ("LSUp","Analógico para cima",273,395,0,-34),
            ("LSDown","Analógico para baixo",273,514,0,37),
            ("LSLeft","Analógico para a esquerda",211,454,-46,0),
            ("LSRight","Analógico para a direita",334,454,47,0),
            ("CUp","C para cima",838,698,0,-34),
            ("CDown","C para baixo",838,775,0,39),
            ("CLeft","C para a esquerda",794,737,-45,0),
            ("CRight","C para a direita",880,737,46,0),
        ]:
            button(x,y,40,40,key,name,(dx,dy))
    elif model == "gamegear":
        dpad([(214,390),(214,511),(154,453),(276,453)],58,58)
        button(1255,308,68,64,"Start","Start",(20,-36))
        button(1253,519,92,92,"B","Botão 1",(-42,24),circle=True)
        button(1356,421,88,88,"A","Botão 2",(50,12),circle=True)
    elif model in ("gb","gbc"):
        if model == "gb":
            dpad([(247,947),(247,1070),(179,1007),(312,1007)],61,58)
            points = [(678,1029,116,"B","B",(-34,23)), (827,974,116,"A","A",(43,1))]
            system = [(382,1212,"Select","Select",(-47,20)), (535,1213,"Start","Start",(44,26))]
        else:
            dpad([(229,970),(229,1101),(167,1040),(290,1040)],58,58)
            points = [(650,1080,120,"B","B",(-27,31)), (812,1027,120,"A","A",(39,2))]
            system = [(426,1287,"Select","Select",(-45,26)), (559,1287,"Start","Start",(43,26))]
        for x,y,d,key,name,tag in points:
            button(x,y,d,d,key,"Botão "+name,tag,circle=True,legend=name if model=="gbc" else "",font_size=13)
        for x,y,key,name,tag in system:
            legend = name.upper() if model=="gbc" else ""
            button(x,y,113,47,key,name,tag,legend=legend,legend_xy=(x,y+95),font_size=11)
    elif model == "gba":
        dpad([(301,326),(301,417),(248,373),(353,373)],74,61)
        button(295,105,197,45,"L","Botão L",(0,-42),legend="L",font_size=14)
        button(1445,104,197,45,"R","Botão R",(0,-42),legend="R",font_size=14)
        button(395,571,57,57,"Start","Start",(-51,-3),circle=True)
        button(396,657,57,57,"Select","Select",(-53,7),circle=True)
        button(1372,409,99,99,"B","Botão B",(-2,-45),circle=True)
        button(1512,369,100,100,"A","Botão A",(48,-3),circle=True)


    elif model == "jaguar":
        dpad([(351,285),(351,425),(283,359),(420,359)],53,55)
        button(598,462,64,31,"Select","Pause",(-48,15))
        button(701,455,64,31,"Start","Option",(46,15))
        for x,y,key,label,tag in [
            (1059,289,"A","A",(38,-19)),(976,372,"B","B",(48,4)),(879,469,"Y","C",(56,0)),
        ]:
            button(x,y,122,77,key,f"Botão {label}",tag)
        for y, row in zip((688, 787, 885, 983), ("123", "456", "789", "*0#")):
            for x, key in zip((516, 680, 841), row):
                button(x, y, 117, 45, key, f"Tecla {key}", (35, 17))
    elif model == "mastersystem":
        dpad([(514,297),(514,441),(399,366),(628,366)],71,67)
        button(1192,513,174,174,"B","Botão 1",(0,60),circle=True,
               legend="START",legend_xy=(1248,359),font_size=8)
        button(1444,513,174,174,"A","Botão 2",(0,60),circle=True)
        hidden(450,94,174,"PAUSE · NO CONSOLE","Start","Pause (no console)",(135,0))


    elif model in QUICKSHOT_MODELS:
        dpad([(431,327),(431,571),(273,429),(593,429)],44,44)
        amiga = model.startswith("amiga")
        button(1202,446,147,112,"B" if amiga else "A","Disparo A",(58,2),legend="A",font_size=23)
        button(1054,530,156,121,"A" if amiga else "B","Disparo B",(12,61),legend="B",font_size=23)
        art.text(*at(746,685),"QUICKSHOT  ·  QS-128F",16,"#e3e7ee")
        art.text(*at(951,292),"MODO",11,"#dddfeb")
        art.text(*at(1106,289),"AUTOFIRE",11,"#dddfeb")
        art.text(*at(868,429),"P1 / P2",11,"#dddfeb")


    elif model == "nes":
        dpad([(343,459),(343,643),(249,548),(440,548)],70,62)
        button(718,621,131,43,"Select","Select",(0,48))
        button(925,621,131,43,"Start","Start",(0,48))
        button(1228,621,149,149,"B","Botão B",(-45,44),circle=True)
        button(1447,621,149,149,"A","Botão A",(47,44),circle=True)
    elif model == "snes":
        dpad([(440,371),(440,558),(349,462),(532,462)],66,65)
        button(426,114,174,26,"L","Botão L",(0,-43),legend="L",font_size=12)
        button(1329,114,174,26,"R","Botão R",(0,-43),legend="R",font_size=12)
        button(748,513,104,44,"Select","Select",(-15,49))
        button(916,513,104,44,"Start","Start",(15,49))
        for x,y,label,tag in [(1350,360,"X",(0,-43)),(1203,458,"Y",(-52,-7)),
                              (1462,495,"A",(56,0)),(1311,590,"B",(0,49))]:
            button(x,y,112,112,label,f"Botão {label}",tag,circle=True)
    elif model in SEGA_GENESIS:
        dpad([(420,418),(420,620),(321,521),(518,521)],68,65)
        button(748,483,132,48,"Start","Start",(0,51))
        for x,y,d,key,label,tag in [
            (949,480,97,"L","X",(-49,-8)),(1081,413,97,"X","Y",(-9,-47)),
            (1206,385,97,"R","Z",(15,-46)),(991,634,128,"Y","A",(-45,38)),
            (1124,574,128,"B","B",(0,56)),(1278,531,128,"A","C",(58,4)),
        ]:
            button(x,y,d,d,key,f"Botão {label}",tag,circle=True,legend=label,font_size=18)
        hidden(670,74,115,"MODE · ATRÁS","Select","Mode (no ombro direito)",(85,0))
    elif model == "3do":
        dpad([(356,398),(356,565),(270,472),(439,472)],63,57)
        button(712,480,103,35,"Select","X · Stop",(0,44))
        button(962,480,103,35,"Start","P · Play/Pause",(0,44))
        button(1209,584,131,131,"Y","Botão A",(-46,31),circle=True)
        button(1335,479,131,131,"B","Botão B",(0,56),circle=True)
        button(1476,391,131,131,"A","Botão C",(62,0),circle=True)
        hidden(289,91,89,"L · ATRÁS","L","Botão L",(-72,0))
        hidden(610,91,89,"R · ATRÁS","R","Botão R",(72,0))
    elif model == "psx":
        dpad([(352,328),(351,487),(274,406),(431,405)],71,68)
        button(350,126,144,76,"L","Botão L1",(-60,0),legend="L1",legend_xy=(350,116))
        button(1187,126,144,76,"R","Botão R1",(58,0),legend="R1",legend_xy=(1187,116))
        button(634,405,73,40,"Select","Select",(-25,47))
        button(894,402,74,47,"Start","Start",(25,47))
        button(555,628,198,198,"L3","Clique do analógico esquerdo",(0,61),circle=True)
        button(974,628,198,198,"R3","Clique do analógico direito",(0,61),circle=True)
        for x,y,key,label,tag in [
            (1186,276,"X","Triângulo",(0,-45)),(1307,402,"A","Círculo",(48,0)),
            (1187,507,"B","Xis",(53,17)),(1067,402,"Y","Quadrado",(-44,-27)),
        ]:
            button(x,y,100,100,key,label,tag,circle=True)
        hidden(275,34,100,"L2 · ATRÁS","L2","Botão L2",(-72,0))
        hidden(621,34,100,"R2 · ATRÁS","R2","Botão R2",(72,0))
    elif model == "dos":
        dpad([(429,288),(429,635),(298,480),(587,480)],53,53)
        button(1028,626,166,166,"B","Botão A",(0,63),circle=True)
        button(1210,519,161,161,"A","Botão B",(62,5),circle=True)


    elif model == "neogeo":
        dpad([(467,247),(467,460),(345,363),(575,363)],48,48)
        button(700,193,75,36,"Select","Select",(0,-37))
        button(871,193,75,36,"Start","Start",(0,-37))
        for x,y,key,label,tag in [
            (822,505,"B","A",(0,51)),(922,424,"A","B",(8,54)),
            (1037,355,"Y","C",(12,55)),(1155,306,"X","D",(47,6)),
        ]:
            button(x,y,99,99,key,f"Botão {label}",tag,circle=True,legend=label,font_size=17)
    elif model == "neogeocd":
        dpad([(438,220),(400,625),(209,397),(619,424)],55,52)
        button(802,454,153,51,"Select","Select",(5,-57))
        button(775,624,153,51,"Start","Start",(0,45))
        for x,y,key,label,tag in [
            (1078,592,"B","A",(0,62)),(1261,550,"A","B",(60,9)),
            (1040,397,"Y","C",(0,-60)),(1222,357,"X","D",(57,-20)),
        ]:
            button(x,y,141,141,key,f"Botão {label}",tag,circle=True)
    elif model == "ps2":
        dpad([(339,329),(339,486),(253,410),(420,410)],65,65)
        button(349,138,141,65,"L","Botão L1",(-61,0),legend="L1",font_size=14)
        button(1200,138,141,65,"R","Botão R1",(62,0),legend="R1",font_size=14)
        button(635,408,74,40,"Select","Select",(-26,50))
        button(906,409,74,44,"Start","Start",(29,50))
        button(549,641,199,199,"L3","Clique do analógico esquerdo",(0,57),circle=True)
        button(984,641,199,199,"R3","Clique do analógico direito",(0,57),circle=True)
        for x,y,key,label,tag in [
            (1203,286,"X","Triângulo",(0,-44)),(1322,409,"A","Círculo",(48,0)),
            (1203,531,"B","Xis",(53,22)),(1082,411,"Y","Quadrado",(-39,-27)),
        ]:
            button(x,y,95,95,key,label,tag,circle=True)
        hidden(275,34,100,"L2 · ATRÁS","L2","Botão L2",(-72,0))
        hidden(621,34,100,"R2 · ATRÁS","R2","Botão R2",(72,0))
    elif model == "psp":
        dpad([(224,358),(224,529),(140,446),(303,446)],58,58)
        button(220,140,161,54,"L","Botão L",(0,-46),legend="L",font_size=15,ink="#313338")
        button(1567,140,161,54,"R","Botão R",(0,-46),legend="R",font_size=15,ink="#313338")
        for x,y,key,label,tag in [
            (1561,351,"X","Triângulo",(4,-43)),(1652,451,"A","Círculo",(51,0)),
            (1561,539,"B","Xis",(0,46)),(1464,447,"Y","Quadrado",(-44,0)),
        ]:
            button(x,y,79,79,key,label,tag,circle=True)
        button(1252,773,88,26,"Select","Select",(-26,44))
        button(1364,773,89,26,"Start","Start",(27,44))


    elif model in ("pcengine", "pcenginecd", "supergrafx"):
        positions = {
            "pcengine": ([(310,451),(310,642),(217,548),(407,548)],(776,598),(991,598),(1290,603),(1497,603),142),
            "pcenginecd": ([(310,538),(310,713),(227,628),(394,628)],(772,675),(968,675),(1264,678),(1458,678),135),
            "supergrafx": ([(350,488),(350,669),(263,578),(438,578)],(784,624),(989,624),(1260,624),(1456,624),132),
        }
        directions, select, run, two, one, diameter = positions[model]
        dpad(directions,62,61)
        button(*select,128,48,"Select","Select",(0,55))
        button(*run,128,48,"Start","Run",(0,55))
        button(*two,diameter,diameter,"B","Botão II",(-5,48),circle=True)
        button(*one,diameter,diameter,"A","Botão I",(33,48),circle=True)
    elif model == "saturn":
        dpad([(409,388),(409,559),(313,476),(499,476)],56,62)
        button(327,116,124,33,"L2","Botão L",(0,-36),legend="L",font_size=15)
        button(1212,116,124,33,"R2","Botão R",(0,-36),legend="R",font_size=15)
        button(755,587,116,48,"Start","Start",(0,45))
        for x,y,diameter,key,label,tag in [
            (958,438,106,"Y","X",(-42,-19)),(1080,375,106,"X","Y",(-7,-45)),
            (1217,336,106,"L","Z",(8,-45)),(988,600,134,"B","A",(-11,53)),
            (1138,527,134,"A","B",(6,55)),(1300,486,134,"R","C",(44,33)),
        ]:
            button(x,y,diameter,diameter,key,f"Botão {label}",tag,circle=True,legend=label,font_size=18)
    elif model == "fbneo":
        dpad([(510,302),(510,644),(358,514),(657,514)],48,46)
        button(1023,210,136,136,"Start","Start do jogador 1",(0,-59),circle=True,
               legend="1P",font_size=19,ink="#292b36")
        for i,(key,x,y) in enumerate(zip(("Y","X","L","B","A","R"),(800,982,1154)*2,(429,429,429,600,600,600))):
            button(x,y,146,146,key,f"Botão {i+1}",(0,-50 if i<3 else 55),circle=True)
        hidden(129,480,105,"FICHA","Select","Ficha (no gabinete)",(0,37))

    return art



def zip_entry(archive, filename, data):
    entry = ZipInfo(filename)
    entry.compress_type = ZIP_DEFLATED
    archive.writestr(entry, data)


def build():
    output = ROOT / "assets" / "controles.zip"
    manifest = []
    with ZipFile(output, "w") as archive:
        for model in sorted(REVIEWS):
            if model in KEYBOARDS:
                zip_entry(archive, f"controles/{model}/teclado.png", keyboard(model).png())
            art = from_reference(model)
            zip_entry(archive, f"controles/{model}/controle.png", art.png())
            manifest.append(f'[controls."{model}"]')
            if model in KEYBOARDS:
                manifest.append("keyboard = true")
            for func,name,x,y,w,h,dx,dy,shape in art.buttons:
                assert 0 < x-w/2 and x+w/2 < W and 0 < y-h/2 and y+h/2 < H, (model,name)
                assert 15 < x+dx < W-15 and 13 < y+dy < H-13, (model,name)
                manifest.extend([
                    f'[[controls."{model}".buttons]]',
                    f'func = {func}',
                    f'name = {json.dumps(name, ensure_ascii=False)}',
                    f'center = [{x:.2f}, {y:.2f}]',
                    f'size = [{w:.2f}, {h:.2f}]',
                    f'tag = [{dx:.2f}, {dy:.2f}]',
                    f'circle = {str(shape=="circle").lower()}',
                ])
        zip_entry(archive,"controles/layouts.toml", "\n".join(manifest)+"\n")
        sources = [f"{model} (controle) {url}" for model,url in REVIEWS.items()]
        sources.extend(f"{model} (teclado) {url}" for model,url in KEYBOARDS.items())
        zip_entry(archive,"controles/fontes-dos-modelos-revisados.txt", "\n".join(sources)+"\n")
    print(f"{len(REVIEWS)} controles e {len(KEYBOARDS)} teclados em {output}")


if __name__ == "__main__":
    build()
