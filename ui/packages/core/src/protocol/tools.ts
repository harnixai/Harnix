/**
 * The engine's built-in tool names, spelled once. The interface asks about a tool by what it does
 * (writes files, runs a command), never by comparing to a name of its own: when the engine
 * renames a tool, this is the one file that follows.
 */

/** The file tools: what a rewind to a tool use puts back. A command's writes are not among them. */
export const FILE_WRITING_TOOLS: ReadonlySet<string> = new Set(["Write", "Edit", "MultiEdit", "NotebookEdit"]);

/** The tools that start a task whose output can be followed: a command, a monitor. */
export const COMMAND_TOOLS: ReadonlySet<string> = new Set(["Bash", "Monitor"]);

/** Tools that search by a pattern; their result is a list, summed up by its length. */
const SEARCH_TOOLS: ReadonlySet<string> = new Set(["Grep", "Glob"]);

export const isFileWritingTool = (name: string): boolean => FILE_WRITING_TOOLS.has(name);
export const isCommandTool = (name: string): boolean => COMMAND_TOOLS.has(name);
export const isSearchTool = (name: string): boolean => SEARCH_TOOLS.has(name);
/** The file-reading tool. */
export const isReadTool = (name: string): boolean => name === "Read";
/** The shell tool: its result's last line (a test run, a build) says the most. */
export const isShellTool = (name: string): boolean => name === "Bash";
