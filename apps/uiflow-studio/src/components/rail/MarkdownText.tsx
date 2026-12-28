import { useState, type ReactNode } from "react";
import { isTauriRuntime, openExternalUrlNative } from "../../lib/daemon";

interface CodeBlockProps {
  lang: string;
  code: string;
}

function CodeBlock({ lang, code }: CodeBlockProps) {
  const [copied, setCopied] = useState(false);

  const handleCopy = () => {
    void navigator.clipboard
      ?.writeText(code)
      .then(() => {
        setCopied(true);
        window.setTimeout(() => setCopied(false), 1600);
      })
      .catch(() => setCopied(false));
  };

  return (
    <div className="fd-code-block">
      <div className="fd-code-head">
        <span>{lang || "code"}</span>
        <button
          type="button"
          onClick={handleCopy}
          className="hover:underline"
          style={{ color: copied ? "var(--fd-ok)" : "var(--fd-muted)" }}
        >
          {copied ? "Copied" : "Copy"}
        </button>
      </div>
      <pre>
        <code>{code}</code>
      </pre>
    </div>
  );
}

function renderInline(text: string, keyPrefix: string): ReactNode[] {
  const tokens: ReactNode[] = [];
  const pattern = /(`[^`]+`|\*\*[^*]+\*\*|\*[^*\n]+\*|\[[^\]]+\]\(https?:\/\/[^\s)]+\)|https?:\/\/[^\s<)]+)/g;
  let lastIndex = 0;
  let match: RegExpExecArray | null;
  let idx = 0;

  while ((match = pattern.exec(text)) !== null) {
    if (match.index > lastIndex) {
      tokens.push(text.slice(lastIndex, match.index));
    }
    const raw = match[0];
    const key = `${keyPrefix}-${idx++}`;

    if (raw.startsWith("`") && raw.endsWith("`")) {
      tokens.push(
        <code key={key} className="fd-inline-code">
          {raw.slice(1, -1)}
        </code>,
      );
    } else if (raw.startsWith("**") && raw.endsWith("**")) {
      tokens.push(<strong key={key}>{renderInline(raw.slice(2, -2), key)}</strong>);
    } else if (raw.startsWith("*") && raw.endsWith("*")) {
      tokens.push(<em key={key} style={{ fontStyle: "italic", color: "inherit" }}>{raw.slice(1, -1)}</em>);
    } else if (raw.startsWith("[")) {
      const linkMatch = /^\[([^\]]+)\]\((https?:\/\/[^\s)]+)\)$/.exec(raw);
      if (linkMatch) {
        const label = linkMatch[1]!;
        const href = linkMatch[2]!;
        tokens.push(
          <a
            key={key}
            href={href}
            target="_blank"
            rel="noopener noreferrer"
            onClick={(e) => {
              if (isTauriRuntime() && href.startsWith("https://")) {
                e.preventDefault();
                void openExternalUrlNative(href);
              }
            }}
          >
            {label}
          </a>,
        );
      } else {
        tokens.push(raw);
      }
    } else if (raw.startsWith("http://") || raw.startsWith("https://")) {
      tokens.push(
        <a
          key={key}
          href={raw}
          target="_blank"
          rel="noopener noreferrer"
          onClick={(e) => {
            if (isTauriRuntime() && raw.startsWith("https://")) {
              e.preventDefault();
              void openExternalUrlNative(raw);
            }
          }}
        >
          {raw}
        </a>,
      );
    } else {
      tokens.push(raw);
    }

    lastIndex = match.index + raw.length;
  }

  if (lastIndex < text.length) {
    tokens.push(text.slice(lastIndex));
  }
  return tokens;
}

export function MarkdownText({ text }: { text: string }) {
  const blocks: ReactNode[] = [];
  const lines = text.replace(/\r\n/g, "\n").split("\n");
  let i = 0;
  let blockIdx = 0;

  while (i < lines.length) {
    const line = lines[i]!;

    // Fenced code block
    const fence = /^```([^\s`]*)\s*$/.exec(line.trimStart());
    if (fence) {
      const lang = fence[1] ?? "";
      const codeLines: string[] = [];
      i++;
      while (i < lines.length && !lines[i]!.trimStart().startsWith("```")) {
        codeLines.push(lines[i]!);
        i++;
      }
      if (i < lines.length) i++;
      blocks.push(<CodeBlock key={`code-${blockIdx++}`} lang={lang} code={codeLines.join("\n")} />);
      continue;
    }

    if (!line.trim()) {
      i++;
      continue;
    }

    // Heading
    const heading = /^(#{1,3})\s+(.+)$/.exec(line);
    if (heading) {
      const level = heading[1]!.length;
      const content = renderInline(heading[2]!, `h-${blockIdx}`);
      if (level === 1) blocks.push(<h1 key={`h-${blockIdx++}`}>{content}</h1>);
      else if (level === 2) blocks.push(<h2 key={`h-${blockIdx++}`}>{content}</h2>);
      else blocks.push(<h3 key={`h-${blockIdx++}`}>{content}</h3>);
      i++;
      continue;
    }

    // Blockquote
    if (line.trimStart().startsWith("> ")) {
      const quoteLines: string[] = [];
      while (i < lines.length && lines[i]!.trimStart().startsWith("> ")) {
        quoteLines.push(lines[i]!.trimStart().slice(2));
        i++;
      }
      blocks.push(
        <blockquote key={`bq-${blockIdx++}`}>
          {renderInline(quoteLines.join(" "), `bq-${blockIdx}`)}
        </blockquote>,
      );
      continue;
    }

    // Unordered list
    if (/^\s*[-*]\s+/.test(line)) {
      const items: string[] = [];
      while (i < lines.length && /^\s*[-*]\s+/.test(lines[i]!)) {
        items.push(lines[i]!.replace(/^\s*[-*]\s+/, ""));
        i++;
      }
      blocks.push(
        <ul key={`ul-${blockIdx++}`}>
          {items.map((item, j) => (
            <li key={j}>{renderInline(item, `ul-${blockIdx}-${j}`)}</li>
          ))}
        </ul>,
      );
      continue;
    }

    // Ordered list
    if (/^\s*\d+\.\s+/.test(line)) {
      const items: string[] = [];
      while (i < lines.length && /^\s*\d+\.\s+/.test(lines[i]!)) {
        items.push(lines[i]!.replace(/^\s*\d+\.\s+/, ""));
        i++;
      }
      blocks.push(
        <ol key={`ol-${blockIdx++}`}>
          {items.map((item, j) => (
            <li key={j}>{renderInline(item, `ol-${blockIdx}-${j}`)}</li>
          ))}
        </ol>,
      );
      continue;
    }

    // Paragraph (preserve soft newlines within same paragraph)
    const paraLines: string[] = [];
    while (
      i < lines.length &&
      lines[i]!.trim() &&
      !lines[i]!.trimStart().startsWith("```") &&
      !/^(#{1,3})\s+/.test(lines[i]!) &&
      !lines[i]!.trimStart().startsWith("> ") &&
      !/^\s*[-*]\s+/.test(lines[i]!) &&
      !/^\s*\d+\.\s+/.test(lines[i]!)
    ) {
      paraLines.push(lines[i]!);
      i++;
    }
    const pKey = `p-${blockIdx++}`;
    blocks.push(
      <p key={pKey}>
        {paraLines.map((pl, j) => (
          <span key={j}>
            {j > 0 ? <br /> : null}
            {renderInline(pl, `${pKey}-${j}`)}
          </span>
        ))}
      </p>,
    );
  }

  return <div className="fd-md">{blocks}</div>;
}
