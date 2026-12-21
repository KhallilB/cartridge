import { Button, Callout, CodeBlock, CopyableText, Dialog, Popover, Status } from "@kb.ui/react";
import { useEffect, useRef, useState } from "react";
import type { McpAccess } from "../ipc/client";
import { type McpConnection, parseErrorPayload } from "../ipc/contracts";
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
          <ConnectionDetails access={access} />
        </Popover.Body>
        <Popover.Footer>
          <Popover.Close render={<Button variant="ghost" size="sm" />}>Close</Popover.Close>
        </Popover.Footer>
      </Popover.Content>
    </Popover>
  );
}

export interface McpConnectionDialogProps extends McpConnectionPanelProps {
  readonly open: boolean;
  readonly onClose: () => void;
}

/** Controlled dialog variant for launching Connect MCP from the Project menu. */
export function McpConnectionDialog({ access, open, onClose }: McpConnectionDialogProps) {
  return (
    <Dialog open={open} onOpenChange={(next) => !next && onClose()}>
      <Dialog.Content
        title="Connect an MCP client"
        description="Run one command in a terminal to let that agent work in Cartridge."
        data-theme="dark"
        className="mcp-popover crt-voice-reads"
      >
        <Dialog.Body>{open ? <ConnectionDetails access={access} /> : null}</Dialog.Body>
        <Dialog.Actions>
          <Dialog.Close render={<Button variant="ghost" size="sm" />}>Close</Dialog.Close>
        </Dialog.Actions>
      </Dialog.Content>
    </Dialog>
  );
}

/** Mounted only while the popover is open, so closing it forgets a shown token. */
function ConnectionDetails({ access }: McpConnectionPanelProps) {
  const [connection, setConnection] = useState<McpConnection | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let active = true;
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
        label="Endpoint"
        value={connection.url}
        linkify={false}
        copyLabel="Copy endpoint"
      />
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
        <Callout tone="warning" icon="!" title="Claude Code and Codex CLI need a helper">
          mcp-stdio-shim is not beside the app. Build it with{" "}
          <code>cargo build -p mcp-stdio-shim</code> (add <code>--release</code> for a release app),
          or put it on your PATH.
        </Callout>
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
  <Callout role="alert" tone="danger" icon="!" title={title}>
    {message}
  </Callout>
);
