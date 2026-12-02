import { wordPageFieldValue } from "./wordPageNumbers.js";

export function WordPageFields({ decorations, sheet, total, paper }) {
  return ["header", "footer"].map((location) => {
    const paragraphs = decorations?.[location];
    if (!paragraphs?.length) return null;
    const Region = location;
    return <Region key={location} className="taoffice-word-paper-fields" data-placement={location}
      style={{ left: paper.paddingLeft, right: paper.paddingRight }}>
      {paragraphs.map(({ runs, alignment }, index) => <p key={index} style={{ textAlign: alignment }}>
        {runs.map(({ text, style, field, image }, run) => image
          ? <img key={run} className="taoffice-word-picture" src={image.src} alt={image.alt} style={{ ...image.style, width: image.width, height: image.height }} />
          : <span key={run} style={style}>
          {field ? wordPageFieldValue(field, sheet, total) : text}
        </span>)}
      </p>)}
    </Region>;
  });
}
