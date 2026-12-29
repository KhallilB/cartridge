import { Button, CodeBlock, Status } from "@kb.ui/react";
import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import type { McpAccess } from "../ipc/client";
import { type McpConnection, type OutsideAgent, parseErrorPayload } from "../ipc/contracts";
import { SlimAlert } from "../ui/SlimAlert";
import "./mcp.css";

const NAMES = { claude: "Claude Code", codex: "Codex", agy: "agy" } as const;

interface Props {
  readonly access: McpAccess;
  /** The screen already says that the helper is missing. */
  readonly quiet?: boolean;
}

const isWindows = (path: string) => /^([a-z]:|\\)\\/i.test(path);

/** Escape PowerShell expansion and smart double-quote delimiters inside Windows paths. */
const quote = (path: string) =>
  isWindows(path) ? `"${path.replace(/[$`“”]/g, "`$&")}"` : `'${path.replaceAll("'", "'\\''")}'`;

/** Commands that go through the shim, which reads the token itself. `other` is the shim alone. */
function stdioCommands({ shimPath, manifestPath }: McpConnection) {
  const shim = shimPath === null ? "mcp-stdio-shim" : quote(shimPath);
  // PowerShell drops a bare -- when the client is an npm .ps1 wrapper.
  const end = isWindows(manifestPath) ? '"--"' : "--";
  const run = `${shim} --manifest ${quote(manifestPath)}`;
  const server = `cartridge ${end} ${run}`;
  return {
    claude: `claude mcp add --scope user ${server}`,
    codex: `codex mcp add ${server}`,
    agy: `agy mcp add ${server}`,
    other: run,
  };
}

/** What was read, or why it couldn't be. Null while reading. */
type Read<T> = { readonly value: T } | { readonly error: string } | null;

function useRead<T>(access: McpAccess, read: (access: McpAccess) => Promise<T>): Read<T> {
  const [result, setResult] = useState<Read<T>>(null);
  useEffect(() => {
    let active = true;
    read(access).then(
      (value) => active && setResult({ value }),
      (error) => active && setResult({ error: parseErrorPayload(error).message }),
    );
    return () => {
      active = false;
    };
  }, [access, read]);
  return result;
}

const readAgents = (access: McpAccess) =>
  Promise.all([access.outsideAgents(), access.connection()]);
const readConnection = (access: McpAccess) => access.connection();

/** One line per agent, with Connect only when there is something to do. */
export function TerminalAgents({ access, quiet }: Props) {
  const read = useRead(access, readAgents);
  const title = useId();
  const canConnect = read !== null && "value" in read && read.value[1].shimPath !== null;
  return (
    <section className="mcp-panel mcp-terminal" aria-labelledby={title}>
      <h2 id={title} className="crt-agent-onboarding-title crt-voice-names">
        Use Cartridge from your terminal
      </h2>
      <p className="mcp-note">Connect once. It keeps working after Cartridge restarts.</p>
      {read && "error" in read && (
        <SlimAlert tone="danger" title="Your agents couldn't be checked.">
          {read.error}
        </SlimAlert>
      )}
      {read && "value" in read && (
        <>
          <ul className="mcp-agents">
            {read.value[0].map((agent) => (
              <AgentLine key={agent.id} access={access} agent={agent} canConnect={canConnect} />
            ))}
          </ul>
          {!canConnect && !quiet && (
            <SlimAlert tone="warning" title="Cartridge's helper is missing.">
              Set up by hand says how to build it.
            </SlimAlert>
          )}
        </>
      )}
    </section>
  );
}

function stateWords({ installed, registration }: OutsideAgent, canConnect: boolean) {
  if (registration === "current") return "Connected";
  if (!installed) return "Not found on this computer";
  switch (registration) {
    case "outdated":
      return "Needs connecting again";
    case "disabled":
      return "Turned off in its settings";
    case "unreadable":
      return "Its settings can't be read";
    case "none":
      return canConnect ? null : "Not connected";
  }
}

interface AgentLineProps extends Props {
  readonly agent: OutsideAgent;
  readonly canConnect: boolean;
}

function AgentLine({ access, agent, canConnect }: AgentLineProps) {
  const [shown, setShown] = useState(agent);
  const [added, setAdded] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const name = NAMES[shown.id];
  const { installed, registration } = shown;
  const offer =
    canConnect && installed && registration !== "current" && registration !== "unreadable";
  const words = added ? `Connected. Restart ${name} to use it.` : stateWords(shown, canConnect);
  const row = useRef<HTMLLIElement>(null);
  useLayoutEffect(() => {
    // Connect is gone now, so the focus it had goes to its row.
    if (added && document.activeElement?.contains(row.current)) row.current?.focus();
  }, [added]);

  const connect = async () => {
    setBusy(true);
    setError(null);
    try {
      setShown(await access.connectAgent(shown.id));
      setAdded(true);
    } catch (err) {
      setError(parseErrorPayload(err).message);
    } finally {
      setBusy(false);
    }
  };

  return (
    <li ref={row} tabIndex={-1} aria-label={name}>
      <div className="mcp-actions">
        <span className="mcp-agent-name">{name}</span>
        {/* Always here, so that a change in it is read out. */}
        <output>
          {words && (
            <Status
              tone={registration === "current" ? "success" : "neutral"}
              icon={registration === "current" ? "✓" : undefined}
            >
              {words}
            </Status>
          )}
        </output>
        {offer && (
          <Button
            variant="secondary"
            size="sm"
            className="mcp-agent-connect"
            loading={busy}
            aria-label={`Connect ${name}`}
            onClick={() => void connect()}
          >
            Connect
          </Button>
        )}
      </div>
      {error && (
        <SlimAlert tone="danger" title={`${name} wasn't connected.`}>
          {error}
        </SlimAlert>
      )}
    </li>
  );
}

/** The address and commands, for another agent or when Connect doesn't work. No token. */
export function ByHand({ access, quiet }: Props) {
  const read = useRead(access, readConnection);
  if (!read) return null;
  if ("error" in read) {
    return (
      <SlimAlert tone="danger" title="The MCP server can't be reached.">
        {read.error}
      </SlimAlert>
    );
  }
  const { url, shimPath } = read.value;
  const commands = stdioCommands(read.value);
  const rows = [
    [NAMES.claude, commands.claude],
    [NAMES.codex, commands.codex],
    [NAMES.agy, commands.agy],
    ["Another agent", commands.other],
  ] as const;
  return (
    <div className="mcp-panel">
      <p className="mcp-note">For another agent, or if Connect doesn't work.</p>
      <CodeBlock language="text" title="Address" copyLabel="Copy address">
        {url}
      </CodeBlock>
      <p className="mcp-note">
        It changes when Cartridge restarts and needs a key, so connect with a command below.
      </p>
      {rows.map(([label, command]) => (
        <CodeBlock key={label} language="text" title={label} copyLabel={`Copy ${label} command`}>
          {command}
        </CodeBlock>
      ))}
      {shimPath === null && !quiet && (
        <SlimAlert tone="warning" title="Cartridge's helper is missing.">
          Build it with <code>cargo build -p mcp-stdio-shim</code> (add <code>--release</code> for a
          release app), or put it on your PATH.
        </SlimAlert>
      )}
    </div>
  );
}
