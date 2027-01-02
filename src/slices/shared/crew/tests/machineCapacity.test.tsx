import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { LocaleProvider } from "#locale";
import View, { Detail } from "../ui/web/view";

const GiB = 1024 ** 3;
const computer = { id: "local", name: "Studio", platform: "macOS", online: true };
const data = {
  members: [],
  subscriptions: [],
  machines: [computer, { ...computer, id: "desk" }, { ...computer, id: "lab", online: false }],
};
const local = {
  processor: "Apple M2", hostCpus: 8, hostMemory: 16 * GiB, dockerCpus: 8, dockerMemory: 11.67 * GiB,
  cpuPercent: 90, ramPercent: 90,
};

test("Devices counts local and remote computers online plus phones, with a progress indicator while refreshing", () => {
  const panel = (busy: boolean) => renderToStaticMarkup(
    <LocaleProvider initial="en">
      <View directory={data} onlinePhones={2} devicesLoading={busy} />
    </LocaleProvider>,
  );
  expect(panel(true)).toMatch(/aria-label="Devices 4"[^>]*aria-busy="true"[^>]*>.*?Devices <span>4<\/span>/);
  expect(panel(false)).not.toContain('aria-busy="true"');
  expect(panel(false)).toContain("Devices <span>4</span>");
});

test("Computers and Phones each say their part of the number on Devices", () => {
  const panel = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <View directory={data} tab="machines" onlinePhones={1} phonePanel={<p />} />
    </LocaleProvider>,
  );
  expect(panel).toContain("Devices <span>3</span>");
  expect(panel).toContain("Computers <span>2</span>");
  expect(panel).toContain("Phones <span>1</span>");
});

test("the list and card scale the project share to hardware and mark the Docker ceiling", () => {
  const noop = () => undefined;
  const machineResources = { local };
  const list = <View directory={data} tab="machines" machineResources={machineResources} />;
  const card = <Detail data={data} item={computer} machineResources={machineResources} go={noop} edit={noop} change={noop} locked />;
  for (const screen of [list, card]) {
    const html = renderToStaticMarkup(<LocaleProvider initial="ru">{screen}</LocaleProvider>);
    expect(html.match(/role="meter"/g)).toHaveLength(2);
    expect(html).toContain("Apple M2 · 8 ядер · 16 ГиБ");
    expect(html).toContain("Выделено проекту");
    expect(html).toContain('aria-valuetext="7,2 / 8 ядер · 90%"');
    expect(html).toContain('aria-valuetext="10,5 / 16 ГиБ · 66% · Docker 11,67 ГиБ"');
    expect(html).toContain('aria-valuenow="66"');
    expect(html).toContain("width:65.64%");
    expect(html.match(/left:[\d.]+%/g)).toEqual(["left:72.94%"]);
  }
});

test.each([["en", "11.67"], ["pt-BR", "11,67"]] as const)(
  "different CPU and RAM shares work without inventing physical specifications in %s",
  (language, memory) => {
    const desk = { dockerCpus: 10, dockerMemory: 11.67 * GiB, cpuPercent: 50, ramPercent: 100 };
    const html = renderToStaticMarkup(
      <LocaleProvider initial={language}>
        <View directory={data} tab="machines" machineResources={{ desk }} />
      </LocaleProvider>,
    );
    expect(html).not.toContain(">PC<");
    expect(html).toContain("<strong>5</strong>");
    expect(html).toContain("width:50%");
    expect(html).toContain("<strong>" + memory + "</strong>");
    expect(html).toContain("width:100%");
  },
);

test("all of Docker can still be only part of the machine, including CPU", () => {
  const resources = { ...local, dockerCpus: 4, cpuPercent: 50, ramPercent: 100 };
  const html = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <View directory={data} tab="machines" machineResources={{ local: resources }} />
    </LocaleProvider>,
  );
  expect(html).toContain('aria-valuetext="2 / 8 cores · 25% · Docker 4 cores"');
  expect(html).toContain("width:25%");
  expect(html).toContain("left:50%");
  expect(html).toContain('aria-valuetext="11.67 / 16 GiB · 73% · Docker 11.67 GiB"');
  expect(html).toContain("width:72.94%");
});

test("the ship includes offline computers and excludes phones, stale records and Docker budgets", () => {
  const resources = { local: { ...local, hostCpus: 10 }, lab: local, ghost: local };
  const directory = { ...data, machines: [computer, { ...computer, id: "lab", online: false }] };
  const list = renderToStaticMarkup(
    <LocaleProvider initial="ru">
      <View directory={directory} tab="machines" onlinePhones={3} machineResources={resources} />
    </LocaleProvider>,
  );
  expect(list).toContain('aria-label="Всего на корабле"');
  expect(list).toContain("<strong>18</strong> ядер");
  expect(list).toContain("<strong>32</strong> ГиБ");
});

test("a partial report does not pass off a Docker budget or a partial sum as the ship total", () => {
  const desk = { dockerCpus: 4, dockerMemory: 8 * GiB, cpuPercent: 100, ramPercent: 100 };
  const list = renderToStaticMarkup(
    <LocaleProvider initial="ru">
      <View directory={data} tab="machines" machineResources={{ local, desk, lab: local }} />
    </LocaleProvider>,
  );
  expect(list).not.toContain("Всего на корабле");
  expect(list).toContain("Apple M2");
});
