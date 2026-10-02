"""Generated demo files for the README screenshots: gradient photos, small PDFs and some text and code files.
Everything is made up; nothing comes from a real folder."""
import os, random, time, math
from PIL import Image, ImageDraw, ImageFilter

ROOT = r'C:\BusterDemo'
random.seed(7)
NOW = time.time()

def touch(path, days):
    t = NOW - days * 86400 - random.randint(0, 80000)
    os.utime(path, (t, t))

def mk(path):
    os.makedirs(os.path.dirname(path), exist_ok=True)

def lerp(a, b, t):
    return tuple(int(a[i] + (b[i] - a[i]) * t) for i in range(3))

def sky(w, h, top, bottom):
    im = Image.new('RGB', (w, h))
    d = ImageDraw.Draw(im)
    for y in range(h):
        d.line([(0, y), (w, y)], fill=lerp(top, bottom, y / h))
    return im

def photo(kind, palette, w, h):
    top, bot, accent = palette
    im = sky(w, h, top, bot)
    d = ImageDraw.Draw(im, 'RGBA')
    if kind == 'sun':
        cx, cy, r = random.randint(w // 3, 2 * w // 3), random.randint(h // 5, h // 3), h // 6
        d.ellipse([cx - r, cy - r, cx + r, cy + r], fill=accent + (235,))
        for i, shade in enumerate((0.55, 0.38, 0.22)):
            pts = [(0, h)]
            base = h * (0.62 + i * 0.1)
            for x in range(0, w + 40, 40):
                pts.append((x, base + math.sin(x / 90 + i * 2) * 28))
            pts.append((w, h))
            d.polygon(pts, fill=lerp(bot, (0, 0, 0), shade) + (255,))
    elif kind == 'bars':
        n = 14
        bw = w // n
        for i in range(n):
            bh = random.randint(h // 6, h // 2)
            d.rectangle([i * bw + 6, h - bh, (i + 1) * bw - 6, h], fill=lerp(accent, bot, 0.5) + (190,))
    else:
        for _ in range(26):
            r = random.randint(h // 30, h // 9)
            x, y = random.randint(0, w), random.randint(0, h)
            d.ellipse([x - r, y - r, x + r, y + r], fill=accent + (random.randint(60, 150),))
        im = im.filter(ImageFilter.GaussianBlur(1.2))
    return im

PAL = [((120, 235, 120), (20, 120, 60), (240, 150, 230)), ((235, 240, 110), (80, 150, 40), (150, 150, 230)),
       ((250, 200, 90), (130, 150, 60), (120, 170, 120)), ((240, 110, 150), (60, 20, 30), (150, 240, 220)),
       ((170, 110, 240), (110, 30, 140), (230, 240, 120)), ((250, 190, 110), (60, 50, 30), (150, 190, 240)),
       ((90, 190, 240), (30, 70, 140), (250, 230, 130))]

names = [('Travel', 'sunset_beach', 'sun'), ('Travel', 'mountain_trail', 'dots'), ('Travel', 'city_lights', 'bars'), ('Travel', 'lake_morning', 'sun'),
         ('Travel', 'desert_road', 'dots'), ('Travel', 'forest_path', 'bars'), ('Travel', 'harbor_dusk', 'sun'), ('Travel', 'old_town', 'dots'),
         ('Family', 'birthday_party', 'bars'), ('Family', 'garden_spring', 'sun'), ('Family', 'picnic_park', 'dots'), ('Family', 'first_snow', 'bars'),
         ('Family', 'summer_camp', 'sun'), ('Family', 'grandma_house', 'dots'), ('Work', 'office_view', 'bars'), ('Work', 'team_offsite', 'sun'),
         ('Work', 'whiteboard_plan', 'dots'), ('Work', 'product_launch', 'bars')]
for i, (folder, name, kind) in enumerate(names):
    p = os.path.join(ROOT, 'Photos', folder, name + '.jpg')
    mk(p)
    w, h = random.choice([(1200, 800), (800, 1100), (1200, 800)])
    photo(kind, PAL[i % len(PAL)], w, h).save(p, quality=88)
    touch(p, random.randint(2, 120))

def pdf(path, title, lines):
    mk(path)
    out = []
    objs = []
    content = ['q 0.16 0.22 0.65 rg 50 720 512 22 re f Q', 'BT /F1 11 Tf 1 1 1 rg 60 727 Td (%s) Tj ET' % title.upper(),
               'BT /F2 20 Tf 0.1 0.1 0.15 rg 60 680 Td (%s) Tj ET' % title]
    y = 640
    for ln in lines:
        content.append('BT /F1 10 Tf 0.35 0.35 0.4 rg 60 %d Td (%s) Tj ET' % (y, ln))
        y -= 18
    for i in range(3):
        content.append('q 0.88 0.9 0.98 rg %d 380 150 70 re f Q' % (60 + i * 170))
    stream = '\n'.join(content).encode('latin-1')
    objs.append(b'<< /Type /Catalog /Pages 2 0 R >>')
    objs.append(b'<< /Type /Pages /Kids [3 0 R] /Count 1 >>')
    objs.append(b'<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R /F2 6 0 R >> >> >>')
    objs.append(b'<< /Length %d >>\nstream\n' % len(stream) + stream + b'\nendstream')
    objs.append(b'<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>')
    objs.append(b'<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >>')
    data = b'%PDF-1.4\n'
    offs = []
    for i, o in enumerate(objs, 1):
        offs.append(len(data))
        data += b'%d 0 obj\n' % i + o + b'\nendobj\n'
    x = len(data)
    data += b'xref\n0 %d\n0000000000 65535 f \n' % (len(objs) + 1)
    for o in offs:
        data += b'%010d 00000 n \n' % o
    data += b'trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n' % (len(objs) + 1, x)
    open(path, 'wb').write(data)

body = ['Summary of the year, figures by quarter and the plan for the next one.', 'Revenue grew in every region; costs stayed flat.',
        'Open items are listed on the last page.', 'Prepared for the board meeting.', 'Questions go to the finance team.',
        'All amounts in euros, rounded to the nearest thousand.', 'See the attached tables for details.']
docs = [('Documents', 'annual_report_2025', 'Annual report 2025'), ('Documents', 'invoice_0142', 'Invoice 0142'), ('Documents', 'project_plan', 'Project plan'),
        ('Documents', 'meeting_notes_q3', 'Meeting notes Q3'), ('Downloads', 'invoice_0143', 'Invoice 0143'), ('Downloads', 'annual_report_2024', 'Annual report 2024'),
        ('Work', 'budget_forecast', 'Budget forecast'), ('Work', 'contract_draft', 'Contract draft'), ('Work', 'invoice_0150', 'Invoice 0150'),
        ('Work', 'roadmap_2026', 'Roadmap 2026'), ('Work', 'release_checklist', 'Release checklist'), ('Documents', 'tax_summary', 'Tax summary')]
for folder, name, title in docs:
    p = os.path.join(ROOT, folder, name + '.pdf')
    pdf(p, title, body)
    touch(p, random.randint(3, 150))

def text(path, s, days):
    mk(path)
    open(path, 'w', encoding='utf8', newline='\n').write(s)
    touch(path, days)

P = os.path.join(ROOT, 'Projects', 'invoice-tool')
text(os.path.join(P, 'README.md'), """# Invoice tool

A small command line tool that turns a list of orders into invoices.

## Usage

    invoice-tool build orders.csv --out invoices/

Every invoice gets a number from the numbering file. Totals are checked twice.
""", 6)
text(os.path.join(P, 'src', 'main.rs'), """use std::fs;

mod numbering;

/// Build one invoice per order and write it next to the others.
fn main() {
    let orders = fs::read_to_string("orders.csv").expect("orders.csv");
    for line in orders.lines().skip(1) {
        let invoice = numbering::next_invoice(line);
        println!("wrote invoice {invoice}");
    }
}
""", 3)
text(os.path.join(P, 'src', 'numbering.rs'), """/// The next invoice number: the year, then a counter that never repeats.
pub fn next_invoice(order: &str) -> String {
    let counter = order.len() % 9000 + 1000;
    format!("2026-{counter}")
}
""", 9)
text(os.path.join(P, 'tools', 'check_totals.py'), """import csv, sys

# every invoice total must match the sum of its order lines
for row in csv.DictReader(open(sys.argv[1])):
    lines = [float(row[k]) for k in row if k.startswith('line_')]
    if abs(sum(lines) - float(row['total'])) > 0.005:
        print('invoice', row['number'], 'does not add up')
""", 14)
text(os.path.join(P, 'notes', 'todo.txt'), """- send the March invoice batch
- ask finance about the reverse-charge invoice
- write tests for the numbering file
""", 2)
text(os.path.join(ROOT, 'Documents', 'Notes', 'budget_meeting.md'), """# Budget meeting

- the travel budget stays as it is
- software budget: add two seats
- invoice approvals move to Fridays
""", 5)
text(os.path.join(ROOT, 'Documents', 'Notes', 'ideas.txt'), "weekend project: label the photos\nlook into a faster way to find old invoices\n", 30)
text(os.path.join(ROOT, 'Documents', 'Notes', 'reading_list.md'), "# Reading list\n\n- Designing Data-Intensive Applications\n- The Rust Programming Language\n", 60)
print('done')

# older copies in other folders, for the duplicate finder
import shutil
for src, dst, days in [('Documents/annual_report_2025.pdf', 'Downloads', 40), ('Documents/invoice_0142.pdf', 'Backup', 70), ('Documents/project_plan.pdf', 'Downloads', 25),
                       ('Documents/meeting_notes_q3.pdf', 'Backup', 90), ('Documents/tax_summary.pdf', 'Desktop', 55), ('Work/budget_forecast.pdf', 'Backup', 66),
                       ('Photos/Travel/sunset_beach.jpg', 'Backup', 100), ('Photos/Travel/city_lights.jpg', 'Desktop', 45), ('Photos/Family/first_snow.jpg', 'Backup', 80)]:
    d = os.path.join(ROOT, dst, os.path.basename(src))
    mk(d)
    shutil.copyfile(os.path.join(ROOT, src), d)
    touch(d, days)
    s2 = os.path.join(ROOT, src)
    touch(s2, max(1, days // 3))
