import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import { AtWork } from "#controls";
import { LocaleProvider } from "#locale";
import { WorkChat } from "../ui/web";

const contacts = {
  ada: { name: "Ada", role: "Engineer", online: true, subscription: "Claude", task: "Chart the route" },
  leo: { name: "Leo", role: "Analyst", online: true, subscription: "Claude" },
};

test("the list and the head of a chat show who is in a turn, and nobody who is only online", () => {
  const html = (atWork: string[]) => renderToStaticMarkup(
    <LocaleProvider initial="en">
      <AtWork.Provider value={new Map(atWork.map((id) => [id, undefined]))}>
        <WorkChat contacts={contacts} selectedId="ada" onSelectThread={vi.fn()} paused={false} groupPaused={false}
          onProfile={vi.fn()} loadConversation={vi.fn(async () => [])} onSend={vi.fn()}
          loadGroup={vi.fn(async () => [])} onSendGroup={vi.fn()} />
      </AtWork.Provider>
    </LocaleProvider>,
  );
  // Ada's row and the head of Ada's chat.
  expect(html(["ada"]).match(/data-work-sign/g)).toHaveLength(2);
  expect(html(["ada"])).toContain("Working on: Chart the route");
  expect(html(["leo"])).toContain(">Working<");
  expect(html([])).not.toContain("data-work-sign");
});
