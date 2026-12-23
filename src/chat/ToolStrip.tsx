import { CodeBlock, Disclosure } from "@kb.ui/react";
import { useState } from "react";
import type { EntitySchema } from "../ipc/types";
import { type ToolItem, summarizeTools } from "./toolSummary";

const MAX_PAYLOAD_CHARS = 4000;

const describe = (value: unknown) => {
  const text = JSON.stringify(value, null, 2) ?? "";
  return text.length > MAX_PAYLOAD_CHARS
    ? `${text.slice(0, MAX_PAYLOAD_CHARS)}\n… ${text.length - MAX_PAYLOAD_CHARS} more characters`
    : text;
};

export interface ToolStripProps {
  readonly tools: readonly ToolItem[];
  readonly schemas: readonly EntitySchema[];
}

/** One quiet line for a run of tool calls, opening to exactly what each one returned. */
export function ToolStrip({ tools, schemas }: ToolStripProps) {
  const [open, setOpen] = useState(false);
  return (
    <Disclosure className="crt-tool-strip" open={open} onOpenChange={setOpen}>
      <Disclosure.Trigger>{summarizeTools(tools, schemas)}</Disclosure.Trigger>
      <Disclosure.Panel>
        {open &&
          tools.map((tool) => (
            <div key={tool.id} className="crt-tool-call">
              <p className="wb-palette-meta crt-voice-counts">
                {tool.tool} · {tool.status}
                {tool.message && ` · ${tool.message}`}
              </p>
              {tool.result !== undefined && (
                <CodeBlock language="json" copyable maxHeight={240}>
                  {describe(tool.result)}
                </CodeBlock>
              )}
            </div>
          ))}
      </Disclosure.Panel>
    </Disclosure>
  );
}
