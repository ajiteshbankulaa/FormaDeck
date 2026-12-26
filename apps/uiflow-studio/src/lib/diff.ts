/** Line-oriented diff helpers for previews and escalation review. */

export type DiffKind = "ctx" | "add" | "del";

export interface DiffLine {
  kind: DiffKind;
  text: string;
  oldNo: number | null;
  newNo: number | null;
}

/** LCS-based diff over two small line arrays. */
export function diffLines(before: string[], after: string[]): DiffLine[] {
  const m = before.length;
  const n = after.length;
  const table: number[][] = Array.from({ length: m + 1 }, () => new Array<number>(n + 1).fill(0));
  for (let i = m - 1; i >= 0; i -= 1) {
    for (let j = n - 1; j >= 0; j -= 1) {
      table[i][j] = before[i] === after[j] ? table[i + 1][j + 1] + 1 : Math.max(table[i + 1][j], table[i][j + 1]);
    }
  }

  const lines: DiffLine[] = [];
  let i = 0;
  let j = 0;
  while (i < m && j < n) {
    if (before[i] === after[j]) {
      lines.push({ kind: "ctx", text: before[i], oldNo: i + 1, newNo: j + 1 });
      i += 1;
      j += 1;
    } else if (table[i + 1][j] >= table[i][j + 1]) {
      lines.push({ kind: "del", text: before[i], oldNo: i + 1, newNo: null });
      i += 1;
    } else {
      lines.push({ kind: "add", text: after[j], oldNo: null, newNo: j + 1 });
      j += 1;
    }
  }
  while (i < m) {
    lines.push({ kind: "del", text: before[i], oldNo: i + 1, newNo: null });
    i += 1;
  }
  while (j < n) {
    lines.push({ kind: "add", text: after[j], oldNo: null, newNo: j + 1 });
    j += 1;
  }
  return lines;
}

export function diffSummary(before: string[], after: string[]): { additions: number; deletions: number } {
  const lines = diffLines(before, after);
  return {
    additions: lines.filter((line) => line.kind === "add").length,
    deletions: lines.filter((line) => line.kind === "del").length,
  };
}
