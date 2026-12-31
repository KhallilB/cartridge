// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import { SearchableList } from "./SearchableList";

afterEach(cleanup);

it("drops a search when another choice with the same name is made elsewhere", () => {
  const options = [
    { value: "1", label: "Potion" },
    { value: "2", label: "Potion" },
    { value: "3", label: "Rope" },
  ];
  const ui = (value: string) => (
    <SearchableList label="Item" options={options} value={value} onPick={() => {}} />
  );
  const { rerender } = render(ui("1"));
  const box = screen.getByRole<HTMLInputElement>("combobox", { name: "Item" });
  act(() => box.focus());
  fireEvent.input(box, { target: { value: "ro" }, inputType: "insertText" });
  expect(box.value).toBe("ro");
  rerender(ui("2"));
  expect(box.value).toBe("Potion");
});
