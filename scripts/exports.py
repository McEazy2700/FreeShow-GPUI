"""Open exported documents with two independent readers, then project them.
Run inside an isolated Xvfb session, with the paths created by the Rust tests.
The application never invokes these readers.
"""
from import_visual import exercise
from pathlib import Path
import subprocess
import sys
import tempfile
import zipfile

def check_powerpoint(path):
    from pptx import Presentation
    deck = Presentation(path)
    assert len(deck.slides) == 3
    with zipfile.ZipFile(path) as package:
        for name in package.namelist():
            raw = package.read(name)
            assert b"PRIVATE" not in raw, name
    assert deck.slide_width / deck.slide_height == 16 / 9
    for index in [0, 2]:
        title = next(shape for shape in deck.slides[index].shapes if shape.has_text_frame)
        assert title.text == "Hello & welcome\nAujourd’hui  •  ようこそ", title.text
        first, second = title.text_frame.paragraphs[0].runs
        assert first.font.bold and second.font.italic and second.font.underline
    grid = next(shape.table for shape in deck.slides[1].shapes if shape.has_table)
    assert grid.cell(2,1).text == "24"
    print("Verified PowerPoint order, privacy, multilingual runs, formatting and table", flush=True)

def check_pdf(path):
    raw = subprocess.check_output(["pdftotext", "-layout", path, "-"]).decode()
    assert all(s in raw for s in ["Welcome, friends.", "Morning", "lumière", "¡Buenos días", "Afternoon", "(continued)"]), raw[:512]
    assert raw.count("This is an extended reading.") == 72
    assert raw.count("\f") == 4 and "PRIVATE" not in raw and "SECRET" not in raw
    print("Verified PDF text, pagination and privacy", flush=True)

if __name__ == "__main__":
    _, _, app, pdf, deck = sys.argv
    pdf, deck = Path(pdf), Path(deck)
    check_powerpoint(deck)
    check_pdf(pdf)
    for path, words in [(deck, ["WELCOME", "GATHERING", "WELCOME"]), (pdf, ["MORNING", "AFTERNOON"])]:
        with tempfile.TemporaryDirectory() as folder:
            exercise(Path(app).resolve(), Path(folder), (path.name,path.read_bytes(),words))
