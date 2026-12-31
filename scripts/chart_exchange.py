"""Cross-check exported native chart data through independent Office readers."""
from io import BytesIO
from pathlib import Path
import sys
import zipfile
from pptx import Presentation
from openpyxl import load_workbook

sample=Path(sys.argv[1])
deck=Presentation(sample)
charts=[shape.chart for slide in deck.slides for shape in slide.shapes if shape.has_chart]
assert len(charts)==4
with zipfile.ZipFile(sample) as bundle:
    sheets=[name for name in bundle.namelist() if name.endswith(".xlsx")]
    assert len(sheets)==len(charts)
    for i,(chart,kind) in enumerate(zip(charts,["COLUMN_CLUSTERED","LINE_MARKERS","PIE","DOUGHNUT"]),1):
        assert str(chart.chart_type).startswith(kind)
        labels=[category.label for category in chart.plots[0].categories]
        values=chart.series[0].values
        assert len(labels)==len(values)==3
        workbook=load_workbook(BytesIO(bundle.read(f"ppt/embeddings/values{i}.xlsx")))
        rows=list(workbook.active.values)
        assert rows[1:]==list(zip(labels,values))
        assert all(cell.data_type!='f' for row in workbook.active.rows for cell in row)
        print(kind,labels,values)
