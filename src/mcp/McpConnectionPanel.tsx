import { Button, CodeBlock, CopyableText, Popover, Status } from "@kb.ui/react";
import { useEffect, useRef, useState } from "react";
import type { McpAccess } from "../ipc/client";
import { type McpConnection, type OutsideAgent, parseErrorPayload } from "../ipc/contracts";
import { SlimAlert } from "../ui/SlimAlert";
import "./mcp.css";

const TOKEN_MASK = "••••••••";

const isWindows = (path: string) => /^([a-z]:|\\)\\/i.test(path);

/** Escape PowerShell expansion and smart double-quote delimiters inside Windows paths. */
const quote = (path: string) =>
  isWindows(path) ? `"${path.replace(/[$`“”]/g, "`$&")}"` : `'${path.replaceAll("'", "'\\''")}'`;

/** Claude Code and Codex go through the shim, which reads the token itself. */
function stdioCommands({ shimPath, manifestPath }: McpConnection) {
  const shim = shimPath === null ? "mcp-stdio-shim" : quote(shimPath);
  // PowerShell drops a bare -- when the client is an npm .ps1 wrapper.
  const end = isWindows(manifestPath) ? '"--"' : "--";
  const server = `cartridge ${end} ${shim} --manifest ${quote(manifestPath)}`;
  return {
    claude: `claude mcp add --scope user ${server}`,
    codex: `codex mcp add ${server}`,
  };
}

const agyCommand = ({ url }: McpConnection, token: string) =>
  `agy mcp add --header "Authorization: Bearer ${token}" cartridge ${url}`;

const AGENT_NAMES = { claude: "Claude Code", codex: "Codex CLI", agy: "agy" } as const;

function describeAgent({ id, installed, registration }: OutsideAgent): string {
  const name = AGENT_NAMES[id];
  if (!installed) return `${name} was not found on this computer.`;
  switch (registration) {
    case "current":
      return `${name} is connected.`;
    case "outdated":
      return `${name} is set up for another copy of Cartridge.`;
    case "disabled":
      return `Cartridge is turned off in ${name}'s settings.`;
    case "unreadable":
      return `${name} is installed, but its settings can't be read.`;
    default:
      return `${name} is installed.`;
  }
}

export interface McpConnectionPanelProps {
  readonly access: McpAccess;
}

export function McpConnectionPanel({ access }: McpConnectionPanelProps) {
  return (
    <Popover>
      <Popover.Trigger render={<Button variant="ghost" size="sm" />}>Connect MCP…</Popover.Trigger>
      <Popover.Content
        title="Connect an MCP client"
        description="Run one command in a terminal to let that agent work in Cartridge."
        align="end"
        data-theme="dark"
        className="mcp-popover crt-voice-reads"
      >
        <Popover.Body>
          <McpConnectionDetails access={access} />
        </Popover.Body>
        <Popover.Footer>
          <Popover.Close render={<Button variant="ghost" size="sm" />}>Close</Popover.Close>
        </Popover.Footer>
      </Popover.Content>
    </Popover>
  );
}

/** Mount only while it is on screen, so closing it forgets a shown token. */
export function McpConnectionDetails({ access }: McpConnectionPanelProps) {
  const [connection, setConnection] = useState<McpConnection | null>(null);
  const [agents, setAgents] = useState<readonly OutsideAgent[]>([]);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let active = true;
    // Only a hint: the commands below work without it.
    access.outsideAgents().then(
      (value) => active && setAgents(value),
      () => {},
    );
    access
      .connection()
      .then((value) => active && setConnection(value))
      .catch((err) => active && setError(parseErrorPayload(err).message));
    return () => {
      active = false;
    };
  }, [access]);

  if (error) return <Failure title="The MCP server can't be reached" message={error} />;
  if (!connection) return null;
  const stdio = stdioCommands(connection);
  return (
    <div className="mcp-panel">
      <Status tone="success" icon="●">
        Listening on this computer only
      </Status>
      <CopyableText
        label="Address"
        value={connection.url}
        linkify={false}
        copyLabel="Copy address"
      />
      {agents.length > 0 && (
        <ul className="mcp-agents" aria-label="Agents on this computer">
          {agents.map((found) => (
            <li key={found.id}>{describeAgent(found)}</li>
          ))}
        </ul>
      )}
      <CopyableText
        label="Claude Code"
        value={stdio.claude}
        format="text"
        truncate
        copyLabel="Copy Claude Code command"
      />
      <CopyableText
        label="Codex CLI"
        value={stdio.codex}
        format="text"
        truncate
        copyLabel="Copy Codex CLI command"
      />
      {connection.shimPath === null && (
        <SlimAlert tone="warning" title="Claude Code and Codex CLI need a helper.">
          mcp-stdio-shim is not beside the app. Build it with{" "}
          <code>cargo build -p mcp-stdio-shim</code> (add <code>--release</code> for a release app),
          or put it on your PATH.
        </SlimAlert>
      )}
      <AgyCommand access={access} connection={connection} />
    </div>
  );
}

function AgyCommand({
  access,
  connection,
}: McpConnectionPanelProps & { connection: McpConnection }) {
  const [token, setToken] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const attempt = async (action: () => Promise<void>) => {
    setError(null);
    setCopied(false);
    try {
      await action();
    } catch (err) {
      setError(parseErrorPayload(err).message);
    }
  };
  // One read at a time, or a late second answer would show the token again after Hide.
  const reading = useRef(false);
  const toggle = () =>
    attempt(async () => {
      if (reading.current) return;
      reading.current = true;
      try {
        setToken(token === null ? await access.sessionToken() : null);
      } finally {
        reading.current = false;
      }
    });
  const copy = () =>
    attempt(async () => {
      const command = access.sessionToken().then((secret) => agyCommand(connection, secret));
      const text = command.then((value) => new Blob([value], { type: "text/plain" }));
      // WebKit only allows a copy that starts inside the click, so the text goes in as a promise.
      await Promise.all([
        command,
        navigator.clipboard.write([new ClipboardItem({ "text/plain": text })]),
      ]);
      setCopied(true);
    });

  return (
    <section className="mcp-client" aria-label="agy">
      <span>agy</span>
      <CodeBlock copyable={false} className="mcp-command">
        {agyCommand(connection, token ?? TOKEN_MASK)}
      </CodeBlock>
      <div className="mcp-actions">
        <Button variant="secondary" size="sm" onClick={copy}>
          Copy agy command
        </Button>
        <Button variant="ghost" size="sm" onClick={toggle}>
          {token === null ? "Show token" : "Hide token"}
        </Button>
        <output>{copied && "Copied, token included."}</output>
      </div>
      {error && <Failure title="The token wasn't copied or shown" message={error} />}
      <p className="mcp-note">
        Run this one again each time Cartridge restarts: its port and token change.
      </p>
    </section>
  );
}

const Failure = ({ title, message }: { title: string; message: string }) => (
  <SlimAlert tone="danger" title={`${title}.`}>
    {message}
  </SlimAlert>
);
