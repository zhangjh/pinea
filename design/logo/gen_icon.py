# -*- coding: utf-8 -*-
import math, os, subprocess

OUT = os.path.dirname(os.path.abspath(__file__))
CX, CY = 512.0, 470.0
RO, RI = 252.0, 150.0
RM = (RO + RI) / 2.0
TH = RO - RI
TH_START, TH_CAP = 162.0, 114.0
TH_END = TH_CAP + 360.0
TIP = (298.0, 770.0)


def pt(theta, r):
    a = math.radians(theta)
    return (CX + r * math.cos(a), CY + r * math.sin(a))


def ring_tail_path():
    o_s, o_e = pt(TH_START, RO), pt(TH_END, RO)
    i_e, i_s = pt(TH_END, RI), pt(TH_START, RI)
    big = 1
    d = [f"M{o_s[0]:.1f} {o_s[1]:.1f}",
         f"A{RO} {RO} 0 {big} 1 {o_e[0]:.1f} {o_e[1]:.1f}",           # 外弧顺时针
         f"A{TH/2} {TH/2} 0 0 1 {i_e[0]:.1f} {i_e[1]:.1f}",          # 圆头帽
         f"A{RI} {RI} 0 {big} 0 {i_s[0]:.1f} {i_s[1]:.1f}",          # 内弧逆时针
         f"C{i_s[0]+22:.1f} {i_s[1]+88:.1f} {TIP[0]+44:.1f} {TIP[1]-110:.1f} {TIP[0]:.1f} {TIP[1]:.1f}",
         f"C{TIP[0]-16:.1f} {TIP[1]-116:.1f} {o_s[0]-22:.1f} {o_s[1]-88:.1f} {o_s[0]:.1f} {o_s[1]:.1f} Z"]
    return " ".join(d)


def needle_path(base, tip, width, bend=0.0):
    bx, by = base; tx, ty = tip
    dx, dy = tx - bx, ty - by
    L = math.hypot(dx, dy)
    nx, ny = -dy / L, dx / L
    mx, my = (bx + tx) / 2, (by + ty) / 2
    cx, cy = mx + nx * bend * 2, my + ny * bend * 2
    lx, ly = cx + nx * width, cy + ny * width
    rx, ry = cx - nx * width, cy - ny * width
    return (f"M{bx:.1f} {by:.1f} Q{lx:.1f} {ly:.1f} {tx:.1f} {ty:.1f} "
            f"Q{rx:.1f} {ry:.1f} {bx:.1f} {by:.1f} Z")


def icon(mode="dark", rx=230):
    ring, ndl = ring_tail_path(), needle_path((450, 550), (646, 398), 54, bend=-4)
    if mode == "mark":
        # 透明底版：去掉底与圆角，主形按外接框放大到约 88% 画布并居中
        # （与系统里其他应用图标的可视体量对齐，94% 会显得偏大）
        P = (f'<g transform="translate(512,512) scale(1.62) translate(-512,-494)">'
             f'<path d="{ring}" fill="url(#rib)"/><path d="{ndl}" fill="url(#nd)"/></g>')
    else:
        # 有底版：外接框缩到画布约 76%，留出图标边距
        P = (f'<g transform="translate(512,510) scale(1.41) translate(-512,-494)">'
             f'<path d="{ring}" fill="url(#rib)"/><path d="{ndl}" fill="url(#nd)"/></g>')
    if mode == "mark":
        defs = (f'<defs><linearGradient id="rib" x1="0.1" y1="0" x2="0.9" y2="1">'
                f'<stop offset="0" stop-color="#3BBE8E"/><stop offset="1" stop-color="#1C7F5E"/></linearGradient>'
                f'<linearGradient id="nd" x1="0" y1="1" x2="1" y2="0">'
                f'<stop offset="0" stop-color="#1C7F5E"/><stop offset="1" stop-color="#35B489"/></linearGradient></defs>')
        bg = ""
    elif mode == "dark":
        defs = (f'<defs><linearGradient id="bg" x1="0" y1="0" x2="0" y2="1">'
                f'<stop offset="0" stop-color="#173A2E"/><stop offset="1" stop-color="#0A1D17"/></linearGradient>'
                f'<radialGradient id="gl" cx="0.5" cy="0.42" r="0.52">'
                f'<stop offset="0" stop-color="#49C38C" stop-opacity="0.16"/>'
                f'<stop offset="1" stop-color="#49C38C" stop-opacity="0"/></radialGradient>'
                f'<linearGradient id="rib" x1="0.1" y1="0" x2="0.9" y2="1">'
                f'<stop offset="0" stop-color="#63DB97"/><stop offset="1" stop-color="#2AA07B"/></linearGradient>'
                f'<linearGradient id="nd" x1="0" y1="1" x2="1" y2="0">'
                f'<stop offset="0" stop-color="#86DFA6"/><stop offset="1" stop-color="#DCF6E3"/></linearGradient></defs>')
        bg = (f'<rect x="0" y="0" width="1024" height="1024" rx="{rx}" fill="url(#bg)"/>'
              f'<rect x="0" y="0" width="1024" height="1024" rx="{rx}" fill="url(#gl)"/>')
    else:
        defs = (f'<defs><linearGradient id="bg" x1="0" y1="0" x2="0" y2="1">'
                f'<stop offset="0" stop-color="#F8F4E9"/><stop offset="1" stop-color="#EDE6D6"/></linearGradient>'
                f'<linearGradient id="rib" x1="0.1" y1="0" x2="0.9" y2="1">'
                f'<stop offset="0" stop-color="#348F6D"/><stop offset="1" stop-color="#1F6B52"/></linearGradient>'
                f'<linearGradient id="nd" x1="0" y1="1" x2="1" y2="0">'
                f'<stop offset="0" stop-color="#2C8767"/><stop offset="1" stop-color="#57B58A"/></linearGradient></defs>')
        bg = f'<rect x="0" y="0" width="1024" height="1024" rx="{rx}" fill="url(#bg)"/>'
    return (f'<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 1024 1024">'
            f'{defs}{bg}{P}</svg>')


def render(svg_text, path, size=1024):
    s = path[:-4] + ".svg"
    open(s, "w", encoding="utf-8").write(svg_text)
    subprocess.run(["magick", "-background", "none", "-density", "192", s, "-resize", f"{size}x{size}", path], check=True)


if __name__ == "__main__":
    render(icon("dark"), os.path.join(OUT, "pinea-dark.png"))
    render(icon("light"), os.path.join(OUT, "pinea-light.png"))
    print("ok")
