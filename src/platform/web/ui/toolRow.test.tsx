import { isValidElement, type ReactElement, type ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import { ToolRow } from "#controls";

const row = (open: boolean, onToggle = () => undefined) => (
  <ToolRow title="Расписание" icon={<i data-icon="" />} badge="3" open={open} onToggle={onToggle}>
    <p>body</p>
  </ToolRow>
);

function toggleOf(node: ReactNode): ReactElement<{ onClick?: () => void; onKeyDown?: unknown; type?: string }> {
  const frame = ToolRow((node as ReactElement<Parameters<typeof ToolRow>[0]>).props) as ReactElement<{ children: ReactNode[] }>;
  const button = frame.props.children[0];
  if (!isValidElement(button)) throw new Error("no toggle");
  return button as ReactElement<{ onClick?: () => void; onKeyDown?: unknown; type?: string }>;
}

describe("ToolRow: the one row of an agent's card (Расписание, Входящие, Рабочие инструкции)", () => {
  it("is a section with a button that tells whether it is open: icon left, badge and arrow right", () => {
    const closed = renderToStaticMarkup(row(false));
    expect(closed).toMatch(/^<section[^>]*><button type="button"[^>]*aria-expanded="false"/);
    expect(closed).toMatch(/<i data-icon=""><\/i><span>Расписание<\/span><\/span><span[^>]*><span[^>]*>3<\/span><svg/);
    expect(closed).not.toContain("body");
    const open = renderToStaticMarkup(row(true));
    expect(open).toContain('aria-expanded="true"');
    expect(open).toContain("<p>body</p>");
  });

  it("toggles from the keyboard: a native button, so Enter and Space click it, and nothing swallows them", () => {
    const onToggle = vi.fn();
    const toggle = toggleOf(row(false, onToggle));
    expect(toggle.props.type).toBe("button");
    expect(toggle.props.onKeyDown).toBeUndefined();
    toggle.props.onClick?.();
    expect(onToggle).toHaveBeenCalledTimes(1);
  });
});
