# -*- coding: utf-8 -*-
# A30 喂料实测：为"老陈家电维修(合肥)"生成带 ground-truth 的 KB 素材
# 产出: 1 价目表PDF  2 空调故障代码手册DOCX  3 洗衣机故障图册PNG  4 客服FAQ TXT
import os
OUT = os.path.dirname(os.path.abspath(__file__))

FONT_HEI = "C:/Windows/Fonts/simhei.ttf"
FONT_MSYH = "C:/Windows/Fonts/msyh.ttc"

# ============ 1. 价目表 PDF (reportlab) ============
def gen_price_pdf():
    from reportlab.lib.pagesizes import A4
    from reportlab.lib.units import mm
    from reportlab.pdfbase import pdfmetrics
    from reportlab.pdfbase.ttfonts import TTFont
    from reportlab.lib import colors
    from reportlab.platypus import SimpleDocTemplate, Table, TableStyle, Paragraph, Spacer
    from reportlab.lib.styles import getSampleStyleSheet, ParagraphStyle
    font = "hei"
    pdfmetrics.registerFont(TTFont(font, FONT_HEI))
    doc = SimpleDocTemplate(os.path.join(OUT, "老陈家电维修_价目表.pdf"), pagesize=A4,
                            topMargin=18*mm, bottomMargin=18*mm)
    ss = getSampleStyleSheet()
    title = ParagraphStyle("t", parent=ss["Title"], fontName=font, fontSize=20, leading=26)
    h = ParagraphStyle("h", parent=ss["Heading2"], fontName=font, fontSize=13, leading=18, textColor=colors.HexColor("#1a5fb4"))
    n = ParagraphStyle("n", parent=ss["Normal"], fontName=font, fontSize=10.5, leading=15)
    story = [
        Paragraph("老陈家电维修 · 服务收费标准", title),
        Paragraph("（合肥市包河区，明码标价，先检测后报价，修不好不收维修费）", n),
        Spacer(1, 6*mm),
    ]
    def tbl(header, rows):
        data = [header] + rows
        t = Table(data, colWidths=[38*mm, 22*mm, 78*mm])
        t.setStyle(TableStyle([
            ("FONTNAME", (0,0), (-1,-1), font),
            ("FONTSIZE", (0,0), (-1,-1), 9.5),
            ("BACKGROUND", (0,0), (-1,0), colors.HexColor("#1a5fb4")),
            ("TEXTCOLOR", (0,0), (-1,0), colors.white),
            ("GRID", (0,0), (-1,-1), 0.4, colors.grey),
            ("VALIGN", (0,0), (-1,-1), "MIDDLE"),
            ("ROWBACKGROUNDS", (0,1), (-1,-1), [colors.HexColor("#f5f8fc"), colors.white]),
            ("TOPPADDING", (0,0), (-1,-1), 4), ("BOTTOMPADDING", (0,0), (-1,-1), 4),
        ]))
        return t
    story += [
        Paragraph("一、基础服务费", h), Spacer(1, 2*mm),
        tbl(["项目", "价格", "说明"], [
            ["上门费", "50元", "包河/蜀山/庐阳主城区，成功维修可抵扣维修费"],
            ["远程交通费", "单程>20km 加收30元", "市区20公里内不收"],
            ["检测费", "30元", "只检测不维修时收取，转为维修则免检测费"],
            ["高空作业费", "100元/次", "4楼及以上外机作业，含安全绳，1-3楼不收"],
            ["夜间加急费", "50元", "晚22:00后—早7:00前，节假日同价"],
        ]), Spacer(1, 5*mm),
        Paragraph("二、空调维修", h), Spacer(1, 2*mm),
        tbl(["项目", "价格", "说明"], [
            ["加氟(R22定频)", "150元", "1.5P以内，含测压查漏，每增加一个压力+30元"],
            ["加氟(R410变频)", "200元", "需抽真空，1.5P以内"],
            ["清洗内机滤网", "80元", "自己动手可免，师傅上门清洗消毒"],
            ["深度清洗(内外机)", "180元", "含蒸发器高压水枪清洗"],
            ["更换启动电容", "120元", "含配件+人工，常见外机不启动"],
            ["更换内外机主板", "350元起", "视机型，配件费另计"],
            ["补漏+加氟", "260元", "先检漏定位漏点再补焊，杜绝只加氟"],
            ["移机(拆+装)", "220元", "1.5P挂机，含铜管保养，3P柜机380元"],
        ]), Spacer(1, 5*mm),
        Paragraph("三、洗衣机维修", h), Spacer(1, 2*mm),
        tbl(["项目", "价格", "说明"], [
            ["更换排水泵", "160元", "不排水/排水慢，含配件"],
            ["更换进水阀", "120元", "不进水/进水不止"],
            ["更换门锁/电脑板", "200~350元", "滚筒报E码多为门锁，先测后换"],
            ["更换电机", "300元", "波轮不转/异响"],
            ["疏通排水+换排水管", "90元", "堵塞类最常见，先自行查过滤器"],
            ["拆桶深度清洗", "180元", "波轮/滚筒，超保机器提前告知风险"],
        ]), Spacer(1, 5*mm),
        Paragraph("四、冰箱 · 热水器", h), Spacer(1, 2*mm),
        tbl(["项目", "价格", "说明"], [
            ["冰箱加氟/补漏", "260元", "不制冷先测压缩机，排除后再判断"],
            ["冰箱温控器更换", "150元", "冷冻正常冷藏不凉多为温控"],
            ["冰箱压缩机更换", "600元", "含配件，用5年以上建议先评估修换"],
            ["电热水器换镁棒", "120元", "建议每1-2年换，防漏防腐蚀"],
            ["热水器换加热管", "180元", "不加热/加热慢"],
            ["燃气热水器清洗", "100元", "水垢清理+打火检查"],
        ]), Spacer(1, 4*mm),
        Paragraph("保修承诺：换件维修同款故障保修90天，非人为损坏免费返修。维修后开具收据/电子凭证。", n),
    ]
    doc.build(story)
    print("OK pdf")

# ============ 2. 空调故障代码手册 DOCX (python-docx) ============
def gen_fault_docx():
    from docx import Document
    from docx.shared import Pt, RGBColor
    from docx.oxml.ns import qn
    doc = Document()
    def set_cn(run, size=10.5, bold=False):
        run.font.size = Pt(size); run.font.bold = bold
        run.font.name = "宋体"; run._element.rPr.rFonts.set(qn("w:eastAsia"), "宋体")
    p = doc.add_paragraph(); set_cn(p.add_run("常见空调故障代码对照与自查手册"), 18, True)
    p2 = doc.add_paragraph(); set_cn(p2.add_run("（老陈家电维修整理 · 代码仅提示方向，最终以原厂手册为准）"), 10)
    doc.add_paragraph()
    warn = doc.add_paragraph(); set_cn(warn.add_run(
        "重要提醒：出现代码第一步通用操作——断电5至10分钟重新上电，部分临时保护可直接消除。"
        "H1、dF 代表化霜，100%不是故障，冬天制热外机滴水冒白烟属正常现象，切勿被忽悠换件。"), 11, True)
    def block(brand, note, rows):
        t = doc.add_paragraph(); set_cn(t.add_run(brand), 13, True)
        n = doc.add_paragraph(); set_cn(n.add_run(note), 9)
        table = doc.add_table(rows=1, cols=3); table.style = "Light Grid Accent 1"
        hdr = table.rows[0].cells
        for i, h in enumerate(["代码", "含义", "现象与自查方向"]): set_cn(hdr[i].paragraphs[0].add_run(h), 10, True)
        for r in rows:
            c = table.add_row().cells
            for i, v in enumerate(r): set_cn(c[i].paragraphs[0].add_run(v), 9.5)
        doc.add_paragraph()
    block("一、格力（保有量最大，E系列系统保护）", "E开头多为系统保护，F开头为传感器，H多为保护状态。", [
        ["E1", "压缩机高压保护", "开机几分钟停机；外机冷凝器脏堵/通风不足/冷媒过多。自查：清洗外机保证通风"],
        ["E2", "室内防冻结保护", "制冷时内机结冰停机。自查：清洗滤网，缺氟需检漏"],
        ["E3", "压缩机低压保护", "制冷差间歇停机，多为冷媒泄漏。切勿见E3就加氟，先检漏"],
        ["E5", "过流/低电压保护", "电压波动报错。市电偏低、电容衰减"],
        ["E6", "内外机通讯故障(最高频)", "内机有电外机不启动。优先查信号线松动/老鼠咬断/端子氧化，70%只是线路问题，别直接换主板"],
        ["F1~F5", "各温度传感器故障", "探头开路/短路。先查探头是否脱落被挤压再换件"],
        ["H1", "正在化霜(非故障)", "制热正常现象，无需维修"],
    ])
    block("二、美的（含华凌、小天鹅，代码含义与格力差别大）", "E开头多为内机，P开头为外机变频保护。注意：美的E1=内外机通讯，相当于格力E6。", [
        ["E0", "EEPROM存储故障", "主板参数错乱，断电复位无效需换主板"],
        ["E1", "内外机通讯故障", "外机不启动，查信号线（同格力E6）"],
        ["E3", "内风机转速失控", "室内PG风机反馈异常，不转或乱转"],
        ["E5", "室外环境温度传感器故障", "外机温度探头开路/短路"],
        ["P0", "IPM变频模块保护", "先清洗外机散热排除散热不良，再判断模块损坏"],
        ["P4", "压缩机排气温度过高", "严重缺氟或外机散热差"],
    ])
    block("三、海尔", "", [
        ["E1", "室内环境温度传感器故障", "室温探头问题"],
        ["E5", "系统低压保护", "大概率缺氟，需检漏"],
        ["E7", "内外机通讯故障", "查线路连接"],
        ["H1", "化霜运行(正常)", "非故障"],
    ])
    block("四、奥克斯 / TCL（变频机常见）", "", [
        ["E1(奥克斯)", "内外机通讯故障", "信号线问题优先"],
        ["E5(奥克斯)", "压缩机过流过载", "电压/电容/压缩机负载"],
        ["E6(TCL)", "内外机通讯故障", "查线"],
        ["P0(通用)", "变频IPM模块故障", "先排查散热再定损"],
    ])
    tail = doc.add_paragraph(); set_cn(tail.add_run(
        "用户极简自查三步：①断电拔插头静置5-10分钟再通电开机，排除电压误报；"
        "②清洗室内滤网、清理外机周围杂物保证散热；③观察代码是开机立刻报还是运行几分钟后报——"
        "立刻报偏向传感器/主板，运行一会报多为压力/散热/过载。若自查无效请联系持证师傅，切勿自行拆机测压力。"), 10)
    doc.save(os.path.join(OUT, "空调故障代码对照手册.docx"))
    print("OK docx")

# ============ 3. 洗衣机故障图册 PNG (PIL) ============
def gen_washer_png():
    from PIL import Image, ImageDraw, ImageFont
    W, H = 1000, 1400
    img = Image.new("RGB", (W, H), "#f5f8fc")
    d = ImageDraw.Draw(img)
    f_title = ImageFont.truetype(FONT_HEI, 40)
    f_h = ImageFont.truetype(FONT_HEI, 26)
    f_b = ImageFont.truetype(FONT_HEI, 20)
    d.rectangle([0,0,W,110], fill="#1a5fb4")
    d.text((40, 32), "洗衣机 4 大常见问题 · 图文自查卡", font=f_title, fill="white")
    cards = [
        ("① 不排水 / 排水慢", "现象：水留在桶内，程序卡住不转脱水。\n可能原因：排水过滤器被硬币/毛絮堵塞、排水管折弯、排水泵损坏。\n用户先自查：打开右下角过滤器盖清理（垫毛巾接水）。\n老陈报价：疏通换管90元 / 换排水泵160元。"),
        ("② 不脱水 / 桶不转", "现象：洗涤正常但不甩干，或波轮完全不转。\n可能原因：衣物偏载、门锁接触不良、电机/皮带故障、电脑板。\n用户先自查：暂停后手动把衣服摊平再启动试一次。\n老陈报价：门锁200~350元 / 电机300元，先检测后换。"),
        ("③ 底部漏水", "现象：机器下方地面积水。\n可能原因：进排水管接口松动、密封圈老化、洗涤剂过多溢泡。\n用户先自查：检查水龙头接口是否拧紧、改用低泡洗衣液。\n老陈报价：换密封圈/接口处理120元起。"),
        ("④ 滚筒报 E 码停机", "现象：显示屏出现E字样并停止运行。\n可能原因：多为门锁未吸合、进水异常、排水超时。\n用户先自查：关紧舱门、确认水龙头已打开。\n老陈报价：上门检测30元（转维修免），换件90~350元。"),
    ]
    y = 140
    for title, body in cards:
        d.rounded_rectangle([30, y, W-30, y+280], radius=14, fill="white", outline="#c9d6e5", width=2)
        d.text((55, y+20), title, font=f_h, fill="#1a5fb4")
        d.multiline_text((55, y+70), body, font=f_b, fill="#333333", spacing=12)
        y += 310
    img.save(os.path.join(OUT, "洗衣机常见问题图册.png"))
    print("OK png")

# ============ 4. 客服 FAQ 话术 TXT ============
def gen_faq_txt():
    txt = """老陈家电维修 · 客服常见问题（微信公众号自动回复用）

【服务范围】
问：你们修哪些家电？
答：空调（加氟/移机/主板/清洗）、洗衣机、冰箱、热水器（电热+燃气）、油烟机等大小家电都修。品牌不限，格力美的海尔等常见品牌配件齐全。

问：哪些区域上门？
答：合肥包河、蜀山、庐阳主城区正常上门；20公里内不加收，超出按距离补30元车费。太远的话先电话沟通。

【收费与保修】
问：上门怎么收费？
答：上门费50元（成功维修可抵扣维修费）。先检测后报价，检测费30元，转维修就免。所有价格明码标价，不会到场乱加价。

问：修完保修吗？
答：换件维修同款故障保修90天，非人为损坏免费返修。维修后会给您收据或电子凭证。

问：能开发票吗？
答：可以，维修完成后联系客服开电子收据，需要发票提前说明。

【预约与时效】
问：怎么预约？多久能来？
答：微信发“地址+机型+故障现象”即可预约。市区当天或次日上午安排，旺季（7-8月空调高峰）可能顺延到48小时内，会提前告知。

问：晚上能修吗？
答：可以，22点后到早7点属夜间加急，加收50元。紧急情况直接微信留言。

【专业建议类】
问：空调不制冷是不是缺氟了？
答：不一定。缺氟、滤网脏、外机散热差、电容老化都可能。我们师傅到场先测压力和电流，找到原因再报价，绝不缺氟就一股脑加氟（那样漏点没补，一两个月又漏光）。

问：洗衣机报E码要不要马上修？
答：先自查——关紧舱门、看水龙头开没开、清理排水过滤器。如果断电重启后还报，再约师傅上门。滚筒报E码很多是门锁问题，换之前我们会先测，不会让您白花钱。

问：冰箱用了七八年了，修还是换？
答：如果维修报价超过新机一半，建议直接换新（现在有以旧换新补贴更划算）。具体到场检测后我们实话实说，能修就修，不值得修会告诉您。
"""
    with open(os.path.join(OUT, "老陈客服FAQ话术.txt"), "w", encoding="utf-8") as f:
        f.write(txt)
    print("OK txt")

if __name__ == "__main__":
    gen_price_pdf()
    gen_fault_docx()
    gen_washer_png()
    gen_faq_txt()
    print("ALL DONE ->", OUT)
