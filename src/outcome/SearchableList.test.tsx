// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { useState } from "react";
import { afterEach, describe, expect, it } from "vitest";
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

describe("when the name of the current choice changes", () => {
  const named = (label: string) => (
    <>
      <SearchableList
        label="Item"
        options={[
          { value: "1", label },
          { value: "2", label: "Rope" },
        ]}
        value="1"
        onPick={() => {}}
      />
      <input aria-label="Other" defaultValue="Oak Mill" />
    </>
  );
  const start = () => {
    const { rerender } = render(named("Old Mill"));
    const box = screen.getByRole<HTMLInputElement>("combobox", { name: "Item" });
    const other = screen.getByRole<HTMLInputElement>("textbox", { name: "Other" });
    return { box, other, rename: () => rerender(named("Oak Mill")) };
  };
  const selection = (input: HTMLInputElement) => [input.selectionStart, input.selectionEnd];

  it("selects the new one, so that typing replaces it", () => {
    const { box, rename } = start();
    act(() => box.focus());
    expect(selection(box)).toEqual([0, 8]);
    rename();
    expect(box.value).toBe("Oak Mill");
    expect(selection(box)).toEqual([0, 8]);
  });

  it.each(["oak", "Oak Mill"])("leaves typed text and the caret alone: %s", (text) => {
    const { box, rename } = start();
    act(() => box.focus());
    fireEvent.input(box, { target: { value: text }, inputType: "insertText" });
    box.setSelectionRange(2, 2);
    rename();
    expect(box.value).toBe(text);
    expect(selection(box)).toEqual([2, 2]);
  });

  it("takes neither focus nor selection from another box", () => {
    const { box, other, rename } = start();
    act(() => other.focus());
    other.setSelectionRange(3, 3);
    rename();
    expect(document.activeElement).toBe(other);
    expect(selection(other)).toEqual([3, 3]);
    expect(box.selectionStart).toBe(box.selectionEnd);
  });

  it("doesn't take focus when nothing has it", () => {
    const { box, rename } = start();
    rename();
    expect(document.activeElement).toBe(document.body);
    expect(box.selectionStart).toBe(box.selectionEnd);
  });
});

it.each([
  ["another choice", "ro", "Rope"],
  ["the same one again", "pot", "Potion"],
])("selects the name after a pick of %s", async (_, typed, name) => {
  const Picked = () => {
    const [value, setValue] = useState("1");
    const options = [
      { value: "1", label: "Potion" },
      { value: "2", label: "Rope" },
    ];
    return <SearchableList label="Item" options={options} value={value} onPick={setValue} />;
  };
  render(<Picked />);
  const box = screen.getByRole<HTMLInputElement>("combobox", { name: "Item" });
  act(() => box.focus());
  fireEvent.input(box, { target: { value: typed }, inputType: "insertText" });
  await screen.findByRole("option", { name });
  fireEvent.keyDown(box, { key: "Enter" });
  await waitFor(() => expect(box.value).toBe(name));
  expect(document.activeElement).toBe(box);
  expect([box.selectionStart, box.selectionEnd]).toEqual([0, name.length]);
});
