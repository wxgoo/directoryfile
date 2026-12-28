//! Templates for the right-click "New" menu.
//!
//! Explorer offers a handful of everyday file types. An empty file with a
//! `.docx` or `.pdf` extension is not a document — Office and PDF readers
//! reject it — so each template here produces a minimal *valid* file that the
//! target application opens without a repair prompt.

use std::io::Write;
use std::path::Path;

/// File types offered by the "New" submenu (folders use the existing dialog).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NewFileKind {

    Text,
    Bmp,
    Pdf,
    Docx,
    Xlsx,
    Pptx,
    Zip,
}

/// Labels shown in the right-click "New" submenu, in Explorer's order.
pub const MENU_ITEMS: &[(&str, &str, NewFileKind)] = &[
    ("ZIP 压缩文件", "ZIP Archive", NewFileKind::Zip),
    ("BMP 图像", "BMP Image", NewFileKind::Bmp),
    ("Microsoft Word 文档", "Microsoft Word Document", NewFileKind::Docx),
    ("Microsoft Excel 工作表", "Microsoft Excel Worksheet", NewFileKind::Xlsx),
    ("Microsoft PowerPoint 演示文稿", "Microsoft PowerPoint Presentation", NewFileKind::Pptx),
    ("PDF 文档", "PDF Document", NewFileKind::Pdf),
    ("文本文档", "Text Document", NewFileKind::Text),
];

impl NewFileKind {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Text => "txt",
            Self::Bmp => "bmp",
            Self::Pdf => "pdf",
            Self::Docx => "docx",
            Self::Xlsx => "xlsx",
            Self::Pptx => "pptx",
            Self::Zip => "zip",
        }
    }

    /// Explorer-style base name, without the extension.
    pub fn base_name(self, chinese: bool) -> &'static str {
        match (self, chinese) {
            (Self::Text, true) => "新建文本文档",
            (Self::Text, false) => "New Text Document",
            (Self::Bmp, true) => "新建 BMP 图像",
            (Self::Bmp, false) => "New Bitmap Image",
            (Self::Pdf, true) => "新建 PDF 文档",
            (Self::Pdf, false) => "New PDF Document",
            (Self::Docx, true) => "新建 Microsoft Word 文档",
            (Self::Docx, false) => "New Microsoft Word Document",
            (Self::Xlsx, true) => "新建 Microsoft Excel 工作表",
            (Self::Xlsx, false) => "New Microsoft Excel Worksheet",
            (Self::Pptx, true) => "新建 Microsoft PowerPoint 演示文稿",
            (Self::Pptx, false) => "New Microsoft PowerPoint Presentation",
            (Self::Zip, true) => "新建 ZIP 压缩文件",
            (Self::Zip, false) => "New ZIP Archive",
        }
    }

    /// The complete template bytes for this type.
    pub fn bytes(self) -> Result<Vec<u8>, String> {
        match self {
            Self::Text => Ok(Vec::new()),
            Self::Bmp => Ok(bmp_bytes()),
            Self::Pdf => pdf_bytes(),
            Self::Docx => ooxml_zip(DOCX_PARTS),
            Self::Xlsx => ooxml_zip(XLSX_PARTS),
            Self::Pptx => ooxml_zip(PPTX_PARTS),
            Self::Zip => {
                let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
                w.finish()
                    .map(|c| c.into_inner())
                    .map_err(|e| e.to_string())
            }
        }
    }
}

/// Create a fresh file at `path`, choosing a non-colliding Explorer-style name
/// in its parent directory and returning the actual path created.
pub fn create_in_dir(dir: &Path, kind: NewFileKind, chinese: bool) -> Result<std::path::PathBuf, String> {
    let base = kind.base_name(chinese);
    let ext = kind.extension();
    let mut name = format!("{base}.{ext}");
    let mut n = 1;
    while dir.join(&name).exists() {
        name = format!("{base} ({n}).{ext}");
        n += 1;
    }
    let target = dir.join(&name);
    let bytes = kind.bytes()?;
    std::fs::write(&target, &bytes).map_err(|e| e.to_string())?;
    Ok(target)
}

/// 16x16 white 24-bit uncompressed BMP (BITMAPFILEHEADER + INFOHEADER + pixels).
fn bmp_bytes() -> Vec<u8> {
    let width: u32 = 16;
    let height: u32 = 16;
    let row = (width * 3 + 3) & !3;
    let pixels = row * height;
    let file_size = 54 + pixels;
    let mut b = Vec::with_capacity(file_size as usize);
    b.extend_from_slice(b"BM");
    b.extend_from_slice(&file_size.to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes());
    b.extend_from_slice(&54u32.to_le_bytes());
    b.extend_from_slice(&40u32.to_le_bytes()); // BITMAPINFOHEADER size
    b.extend_from_slice(&(width as i32).to_le_bytes());
    b.extend_from_slice(&(height as i32).to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes()); // planes
    b.extend_from_slice(&24u16.to_le_bytes()); // bits per pixel
    b.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    b.extend_from_slice(&pixels.to_le_bytes());
    b.extend_from_slice(&2835u32.to_le_bytes()); // 72 DPI
    b.extend_from_slice(&2835u32.to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes());
    b.resize(file_size as usize, 0xff);
    b
}

/// Minimal one-page PDF with Helvetica available as font F1.
fn pdf_bytes() -> Result<Vec<u8>, String> {
    use lopdf::dictionary;
    use lopdf::{Document, Object, Stream};

    let mut doc = Document::with_version("1.4");
    let pages_id = doc.new_object_id();
    let font_id = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica",
        "Encoding" => "WinAnsiEncoding",
    });
    let content = b"BT /F1 18 Tf 72 760 Td (Directory File) Tj ET".to_vec();
    let content_id = doc.add_object(Stream::new(dictionary! {}, content));
    let page_id = doc.add_object(dictionary! {
        "Type" => "Page",
        "Parent" => pages_id,
        "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
        "Resources" => dictionary! {
            "Font" => dictionary! { "F1" => font_id },
        },
        "Contents" => content_id,
    });
    doc.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => vec![page_id.into()],
            "Count" => 1,
        }),
    );
    let catalog_id = doc.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => pages_id,
    });
    doc.trailer.set("Root", catalog_id);
    let mut out = Vec::new();
    doc.save_to(&mut out).map_err(|e| e.to_string())?;
    Ok(out)
}

/// Write a set of OOXML parts into a zip container.
fn ooxml_zip(parts: &[(&str, &str)]) -> Result<Vec<u8>, String> {
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, body) in parts {
        w.start_file(*name, opts).map_err(|e| e.to_string())?;
        w.write_all(body.as_bytes()).map_err(|e| e.to_string())?;
    }
    w.finish()
        .map(|c| c.into_inner())
        .map_err(|e| e.to_string())
}

const CORE_PROPS: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" \
xmlns:dc=\"http://purl.org/dc/elements/1.1/\" \
xmlns:dcterms=\"http://purl.org/dc/terms/\" \
xmlns:dcmitype=\"http://purl.org/dc/dcmitype/\" \
xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">\
<dc:creator>Directory File</dc:creator>\
<cp:lastModifiedBy>Directory File</cp:lastModifiedBy>\
</cp:coreProperties>";

const APP_PROPS: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<Properties xmlns=\"http://schemas.openxmlformats.org/officeDocument/2006/extended-properties\" \
xmlns:vt=\"http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes\">\
<Application>Directory File</Application>\
</Properties>";

/// Minimal WordprocessingML document.
const DOCX_PARTS: &[(&str, &str)] = &[
    (
        "[Content_Types].xml",
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n",
            "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">",
            "<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>",
            "<Default Extension=\"xml\" ContentType=\"application/xml\"/>",
            "<Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>",
            "<Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/>",
            "<Override PartName=\"/word/settings.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml\"/>",
            "<Override PartName=\"/docProps/core.xml\" ContentType=\"application/vnd.openxmlformats-package.core-properties+xml\"/>",
            "<Override PartName=\"/docProps/app.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.extended-properties+xml\"/>",
            "</Types>"
        ),
    ),
    (
        "_rels/.rels",
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n",
            "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">",
            "<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/>",
            "<Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties\" Target=\"docProps/core.xml\"/>",
            "<Relationship Id=\"rId3\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/extended-properties\" Target=\"docProps/app.xml\"/>",
            "</Relationships>"
        ),
    ),
    (
        "word/_rels/document.xml.rels",
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n",
            "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">",
            "<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/>",
            "<Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings\" Target=\"settings.xml\"/>",
            "</Relationships>"
        ),
    ),
    (
        "word/document.xml",
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n",
            "<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">",
            "<w:body><w:p/>",
            "<w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/>",
            "<w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/>",
            "</w:sectPr></w:body></w:document>"
        ),
    ),
    (
        "word/styles.xml",
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n",
            "<w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">",
            "<w:docDefaults><w:rPrDefault><w:rPr>",
            "<w:rFonts w:ascii=\"Calibri\" w:hAnsi=\"Calibri\" w:eastAsia=\"SimSun\"/>",
            "<w:sz w:val=\"22\"/>",
            "</w:rPr></w:rPrDefault></w:docDefaults>",
            "<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/></w:style>",
            "</w:styles>"
        ),
    ),
    (
        "word/settings.xml",
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n",
            "<w:settings xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">",
            "<w:zoom w:percent=\"100\"/>",
            "</w:settings>"
        ),
    ),
    ("docProps/core.xml", CORE_PROPS),
    ("docProps/app.xml", APP_PROPS),
];

/// Minimal SpreadsheetML workbook with a single empty Sheet1.
const XLSX_PARTS: &[(&str, &str)] = &[
    (
        "[Content_Types].xml",
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n",
            "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">",
            "<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>",
            "<Default Extension=\"xml\" ContentType=\"application/xml\"/>",
            "<Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/>",
            "<Override PartName=\"/xl/worksheets/sheet1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>",
            "<Override PartName=\"/xl/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml\"/>",
            "<Override PartName=\"/docProps/core.xml\" ContentType=\"application/vnd.openxmlformats-package.core-properties+xml\"/>",
            "<Override PartName=\"/docProps/app.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.extended-properties+xml\"/>",
            "</Types>"
        ),
    ),
    (
        "_rels/.rels",
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n",
            "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">",
            "<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"xl/workbook.xml\"/>",
            "<Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties\" Target=\"docProps/core.xml\"/>",
            "<Relationship Id=\"rId3\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/extended-properties\" Target=\"docProps/app.xml\"/>",
            "</Relationships>"
        ),
    ),
    (
        "xl/workbook.xml",
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n",
            "<workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" ",
            "xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">",
            "<sheets><sheet name=\"Sheet1\" sheetId=\"1\" r:id=\"rId1\"/></sheets>",
            "</workbook>"
        ),
    ),
    (
        "xl/_rels/workbook.xml.rels",
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n",
            "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">",
            "<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet1.xml\"/>",
            "<Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/>",
            "</Relationships>"
        ),
    ),
    (
        "xl/worksheets/sheet1.xml",
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n",
            "<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">",
            "<dimension ref=\"A1\"/><sheetViews><sheetView workbookViewId=\"0\"/></sheetViews>",
            "<sheetFormatPr defaultRowHeight=\"15\"/><sheetData/>",
            "</worksheet>"
        ),
    ),
    (
        "xl/styles.xml",
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n",
            "<styleSheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">",
            "<fonts count=\"1\"><font><sz val=\"11\"/><name val=\"Calibri\"/></font></fonts>",
            "<fills count=\"2\"><fill><patternFill patternType=\"none\"/></fill>",
            "<fill><patternFill patternType=\"gray125\"/></fill></fills>",
            "<borders count=\"1\"><border/></borders>",
            "<cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs>",
            "<cellXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\"/></cellXfs>",
            "</styleSheet>"
        ),
    ),
    ("docProps/core.xml", CORE_PROPS),
    ("docProps/app.xml", APP_PROPS),
];

/// Minimal PresentationML deck: one blank slide, master, layout and theme.
const PPTX_PARTS: &[(&str, &str)] = &[
    (
        "[Content_Types].xml",
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n",
            "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">",
            "<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>",
            "<Default Extension=\"xml\" ContentType=\"application/xml\"/>",
            "<Override PartName=\"/ppt/presentation.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml\"/>",
            "<Override PartName=\"/ppt/slideMasters/slideMaster1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slideMaster+xml\"/>",
            "<Override PartName=\"/ppt/slideLayouts/slideLayout1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml\"/>",
            "<Override PartName=\"/ppt/slides/slide1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slide+xml\"/>",
            "<Override PartName=\"/ppt/theme/theme1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.theme+xml\"/>",
            "<Override PartName=\"/ppt/presProps.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.presProps+xml\"/>",
            "<Override PartName=\"/ppt/viewProps.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.viewProps+xml\"/>",
            "<Override PartName=\"/ppt/tableStyles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.tableStyles+xml\"/>",
            "<Override PartName=\"/docProps/core.xml\" ContentType=\"application/vnd.openxmlformats-package.core-properties+xml\"/>",
            "<Override PartName=\"/docProps/app.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.extended-properties+xml\"/>",
            "</Types>"
        ),
    ),
    (
        "_rels/.rels",
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n",
            "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">",
            "<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"ppt/presentation.xml\"/>",
            "<Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties\" Target=\"docProps/core.xml\"/>",
            "<Relationship Id=\"rId3\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/extended-properties\" Target=\"docProps/app.xml\"/>",
            "</Relationships>"
        ),
    ),
    (
        "ppt/presentation.xml",
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n",
            "<p:presentation ", "xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"", " ", "xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"", " ", "xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"", ">",
            "<p:sldMasterIdLst><p:sldMasterId id=\"2147483648\" r:id=\"rId1\"/></p:sldMasterIdLst>",
            "<p:sldIdLst><p:sldId id=\"256\" r:id=\"rId2\"/></p:sldIdLst>",
            "<p:sldSz cx=\"9144000\" cy=\"6858000\" type=\"screen4x3\"/>",
            "<p:notesSz cx=\"6858000\" cy=\"9144000\"/>",
            "</p:presentation>"
        ),
    ),
    (
        "ppt/_rels/presentation.xml.rels",
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n",
            "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">",
            "<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster\" Target=\"slideMasters/slideMaster1.xml\"/>",
            "<Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide\" Target=\"slides/slide1.xml\"/>",
            "<Relationship Id=\"rId3\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme\" Target=\"theme/theme1.xml\"/>",
            "<Relationship Id=\"rId4\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/presProps\" Target=\"presProps.xml\"/>",
            "<Relationship Id=\"rId5\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/viewProps\" Target=\"viewProps.xml\"/>",
            "<Relationship Id=\"rId6\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/tableStyles\" Target=\"tableStyles.xml\"/>",
            "</Relationships>"
        ),
    ),
    (
        "ppt/slideMasters/slideMaster1.xml",
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n",
            "<p:sldMaster ", "xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"", " ", "xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"", " ", "xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"", ">",
            "<p:cSld>", "<p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/></p:spTree>", "</p:cSld>",
            "<p:clrMap bg1=\"lt1\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\" accent1=\"accent1\" accent2=\"accent2\" accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" accent6=\"accent6\" hlink=\"hlink\" folHlink=\"folHlink\"/>",
            "<p:sldLayoutIdLst><p:sldLayoutId id=\"2147483649\" r:id=\"rId1\"/></p:sldLayoutIdLst>",
            "</p:sldMaster>"
        ),
    ),
    (
        "ppt/slideMasters/_rels/slideMaster1.xml.rels",
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n",
            "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">",
            "<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout\" Target=\"../slideLayouts/slideLayout1.xml\"/>",
            "<Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme\" Target=\"../theme/theme1.xml\"/>",
            "</Relationships>"
        ),
    ),
    (
        "ppt/slideLayouts/slideLayout1.xml",
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n",
            "<p:sldLayout ", "xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"", " ", "xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"", " ", "xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"", " type=\"blank\" preserve=\"1\">",
            "<p:cSld name=\"Blank\">", "<p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/></p:spTree>", "</p:cSld>",
            "</p:sldLayout>"
        ),
    ),
    (
        "ppt/slideLayouts/_rels/slideLayout1.xml.rels",
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n",
            "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">",
            "<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster\" Target=\"../slideMasters/slideMaster1.xml\"/>",
            "</Relationships>"
        ),
    ),
    (
        "ppt/slides/slide1.xml",
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n",
            "<p:sld ", "xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"", " ", "xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"", " ", "xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"", ">",
            "<p:cSld>", "<p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/></p:spTree>", "</p:cSld>",
            "<p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr>",
            "</p:sld>"
        ),
    ),
    (
        "ppt/slides/_rels/slide1.xml.rels",
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n",
            "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">",
            "<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout\" Target=\"../slideLayouts/slideLayout1.xml\"/>",
            "</Relationships>"
        ),
    ),
    (
        "ppt/theme/theme1.xml",
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n",
            "<a:theme ", "xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"", " name=\"Office Theme\"><a:themeElements>",
            "<a:clrScheme name=\"Office\">",
            "<a:dk1><a:sysClr val=\"windowText\" lastClr=\"000000\"/></a:dk1>",
            "<a:lt1><a:sysClr val=\"window\" lastClr=\"FFFFFF\"/></a:lt1>",
            "<a:dk2><a:srgbClr val=\"44546A\"/></a:dk2>",
            "<a:lt2><a:srgbClr val=\"E7E6E6\"/></a:lt2>",
            "<a:accent1><a:srgbClr val=\"4472C4\"/></a:accent1>",
            "<a:accent2><a:srgbClr val=\"ED7D31\"/></a:accent2>",
            "<a:accent3><a:srgbClr val=\"A5A5A5\"/></a:accent3>",
            "<a:accent4><a:srgbClr val=\"FFC000\"/></a:accent4>",
            "<a:accent5><a:srgbClr val=\"5B9BD5\"/></a:accent5>",
            "<a:accent6><a:srgbClr val=\"70AD47\"/></a:accent6>",
            "<a:hlink><a:srgbClr val=\"0563C1\"/></a:hlink>",
            "<a:folHlink><a:srgbClr val=\"954F72\"/></a:folHlink>",
            "</a:clrScheme>",
            "<a:fontScheme name=\"Office\">",
            "<a:majorFont><a:latin typeface=\"Calibri Light\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/></a:majorFont>",
            "<a:minorFont><a:latin typeface=\"Calibri\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/></a:minorFont>",
            "</a:fontScheme>",
            "<a:fmtScheme name=\"Office\">",
            "<a:fillStyleLst>",
            "<a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>",
            "<a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>",
            "<a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>",
            "</a:fillStyleLst>",
            "<a:lnStyleLst>",
            "<a:ln w=\"6350\" cap=\"flat\" cmpd=\"sng\" algn=\"ctr\"><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill><a:prstDash val=\"solid\"/></a:ln>",
            "<a:ln w=\"6350\" cap=\"flat\" cmpd=\"sng\" algn=\"ctr\"><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill><a:prstDash val=\"solid\"/></a:ln>",
            "<a:ln w=\"6350\" cap=\"flat\" cmpd=\"sng\" algn=\"ctr\"><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill><a:prstDash val=\"solid\"/></a:ln>",
            "</a:lnStyleLst>",
            "<a:effectStyleLst>",
            "<a:effectStyle><a:effectLst/></a:effectStyle>",
            "<a:effectStyle><a:effectLst/></a:effectStyle>",
            "<a:effectStyle><a:effectLst/></a:effectStyle>",
            "</a:effectStyleLst>",
            "<a:bgFillStyleLst>",
            "<a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>",
            "<a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>",
            "<a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>",
            "</a:bgFillStyleLst>",
            "</a:fmtScheme></a:themeElements></a:theme>"
        ),
    ),
    (
        "ppt/presProps.xml",
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n",
            "<p:presentationPr ", "xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"", " ", "xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"", " ", "xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"", "><p:showPr/></p:presentationPr>"
        ),
    ),
    (
        "ppt/viewProps.xml",
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n",
            "<p:viewPr ", "xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"", " ", "xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"", " ", "xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"", "><p:normalViewPr/><p:slideViewPr/><p:outlineViewPr/><p:notesTextViewPr/><p:sorterViewPr/><p:notesViewPr/><p:gridSpacing cx=\"76200\" cy=\"76200\"/></p:viewPr>"
        ),
    ),
    (
        "ppt/tableStyles.xml",
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n",
            "<a:tblStyleLst ", "xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"", " def=\"{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}\"/>"
        ),
    ),
    ("docProps/core.xml", CORE_PROPS),
    ("docProps/app.xml", APP_PROPS),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn ooxml_entries(bytes: &[u8]) -> std::collections::HashMap<String, String> {
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut map = std::collections::HashMap::new();
        for i in 0..z.len() {
            let mut f = z.by_index(i).unwrap();
            let mut s = String::new();
            std::io::Read::read_to_string(&mut f, &mut s).unwrap();
            map.insert(f.name().to_string(), s);
        }
        map
    }

    fn assert_xml_well_formed(xml: &str, label: &str) {
        // Minimal structural check without an XML crate: tags must balance.
        let mut stack: Vec<&str> = Vec::new();
        for token in xml.split('<').skip(1) {
            let end = token.find('>').unwrap_or(0);
            let tag = &token[..end];
            let name = tag.trim_start_matches('/').split_whitespace().next().unwrap_or("");
            if name.is_empty() || name.starts_with('?') || name.starts_with('!') {
                continue;
            }
            if let Some(rest) = tag.strip_suffix('/') {
                assert!(!rest.is_empty());
                continue;
            }
            if tag.starts_with('/') {
                assert_eq!(stack.pop(), Some(name), "unbalanced tag in {label}: {xml}");
            } else {
                stack.push(name);
            }
        }
        assert!(stack.is_empty(), "unclosed tags in {label}: {stack:?}");
    }

    #[test]
    fn every_template_produces_readable_bytes() {
        for kind in [
            NewFileKind::Text,
            NewFileKind::Bmp,
            NewFileKind::Pdf,
            NewFileKind::Docx,
            NewFileKind::Xlsx,
            NewFileKind::Pptx,
            NewFileKind::Zip,
        ] {
            let b = kind.bytes().unwrap();
            assert!(!b.is_empty() || kind == NewFileKind::Text, "{kind:?} is empty");
            match kind {
                NewFileKind::Bmp => {
                    assert_eq!(&b[..2], b"BM");
                    let file_size = u32::from_le_bytes(b[2..6].try_into().unwrap()) as usize;
                    assert_eq!(file_size, b.len());
                    assert_eq!(u32::from_le_bytes(b[14..18].try_into().unwrap()), 40);
                    assert_eq!(u16::from_le_bytes(b[28..30].try_into().unwrap()), 24);
                    // image crate must accept the generated BMP
                    let decoded = image::load_from_memory_with_format(&b, image::ImageFormat::Bmp);
                    assert!(decoded.is_ok(), "BMP must decode: {:?}", decoded.err());
                }
                NewFileKind::Pdf => {
                    assert!(b.starts_with(b"%PDF-"));
                    let doc = lopdf::Document::load_mem(&b).unwrap();
                    assert_eq!(doc.get_pages().len(), 1);
                }
                NewFileKind::Zip => {
                    let z = zip::ZipArchive::new(std::io::Cursor::new(&b)).unwrap();
                    assert_eq!(z.len(), 0);
                }
                NewFileKind::Docx | NewFileKind::Xlsx | NewFileKind::Pptx => {
                    let parts = ooxml_entries(&b);
                    assert!(parts.contains_key("[Content_Types].xml"), "{kind:?}");
                    assert!(parts.contains_key("_rels/.rels"), "{kind:?}");
                    // Every relationship target must resolve inside the package.
                    let base = match kind {
                        NewFileKind::Docx => "word",
                        NewFileKind::Xlsx => "xl",
                        _ => "ppt",
                    };
                    for (name, xml) in &parts {
                        assert_xml_well_formed(xml, &format!("{kind:?}:{name}"));
                        if !name.ends_with(".rels") {
                            continue;
                        }
                        let dir = name.split_once("/_rels/").map(|(d, _)| d).unwrap_or("");
                        for target in xml.split("Target=\"").skip(1) {
                            let t = target.split('"').next().unwrap();
                            let resolved = if t.starts_with('/') {
                                t.trim_start_matches('/').to_string()
                            } else if dir.is_empty() {
                                t.to_string()
                            } else {
                                format!("{dir}/{t}")
                            };
                            let mut segments: Vec<&str> = Vec::new();
                            for s in resolved.split('/') {
                                if s == ".." {
                                    segments.pop();
                                } else if !s.is_empty() && s != "." {
                                    segments.push(s);
                                }
                            }
                            assert!(
                                parts.contains_key(&segments.join("/")),
                                "{kind:?}: {name} points at missing {t}"
                            );
                        }
                    }
                    assert!(parts.contains_key(&format!("{base}/") ) || parts.keys().any(|k| k.starts_with(&format!("{base}/"))));
                }
                NewFileKind::Text => {}
            }
        }
    }

    #[test]
    fn create_in_dir_uses_explorer_names_and_avoids_collisions() {
        let dir = temp_dir("df-new-file-test");
        let first = create_in_dir(&dir, NewFileKind::Docx, true).unwrap();
        assert!(first.ends_with("新建 Microsoft Word 文档.docx"));
        let second = create_in_dir(&dir, NewFileKind::Docx, true).unwrap();
        assert!(second.ends_with("新建 Microsoft Word 文档 (1).docx"));
        let eng = create_in_dir(&dir, NewFileKind::Pptx, false).unwrap();
        assert!(eng.ends_with("New Microsoft PowerPoint Presentation.pptx"));
        let mut z = zip::ZipArchive::new(std::fs::File::open(&second).unwrap()).unwrap();
        assert!(z.by_name("word/document.xml").is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
