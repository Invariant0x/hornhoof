import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { Portrait, SearchField } from "./controls";
import { initials } from "./Portrait";

test("initials are the first letters of the first two words, and a dot when there is no name", () => {
  expect(initials("  ada  lovelace byron ")).toBe("AL");
  expect(initials("Мира")).toBe("М");
  expect(initials("")).toBe("·");
});

test("a portrait shows one face of a sheet, a whole photo, or what stands for them", () => {
  const sheet = renderToStaticMarkup(<Portrait name="Ada" image="/sheet.webp" position="50% 0%" sheet="500%" />);
  expect(sheet).toContain("background-position:50% 0%;background-size:500% 500%");
  const photo = renderToStaticMarkup(<Portrait name="Ada" image="data:image/png;base64,AA==" online />);
  expect(photo).toContain("background-position:center;background-size:cover");
  expect(photo).toContain('data-online="true"');
  expect(renderToStaticMarkup(<Portrait name="Ada Lovelace" />)).toMatch(/aria-hidden="true">AL<\/span>$/);
  expect(renderToStaticMarkup(<Portrait name="Ada"><svg /></Portrait>)).toContain("<svg></svg>");
});

test("a search field names itself twice and hands the input what is the input's own", () => {
  const html = renderToStaticMarkup(<SearchField className="place" label="Find" value="ab" onChange={() => {}} maxLength={9} />);
  expect(html).toContain("place");
  for (const attribute of ['type="search"', 'placeholder="Find"', 'aria-label="Find"', 'value="ab"', 'maxLength="9"'])
    expect(html).toContain(attribute);
});
