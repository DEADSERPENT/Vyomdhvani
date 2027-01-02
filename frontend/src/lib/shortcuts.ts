/** Every keyboard shortcut, for Settings and the Guide. */
export interface ShortcutGroup { name: string; keys: [keys: string, does: string][] }

export const SHORTCUTS: ShortcutGroup[] = [
  { name: "Everywhere", keys: [
    ["Space · K", "Play or pause"], ["J · ←", "Back 5 seconds"], ["L · →", "Forward 5 seconds"], ["1 to 9", "Open a page by its number"], ["0", "Settings"],
    ["Ctrl+S", "Save the project"], ["Ctrl+Shift+S", "Save it under another name"], ["Ctrl+O", "Open a project"], ["Ctrl+Z", "Undo"], ["Ctrl+Y · Ctrl+Shift+Z", "Redo"],
  ] },
  { name: "Studio views", keys: [["F3", "Timeline or full-size mixer"], ["F4", "Routing"], ["F6", "Analyse"], ["F7", "Room"], ["+ · −", "Zoom in, zoom out"], ["Ctrl+wheel", "Zoom at the pointer"], ["Home", "Go to the start"]] },
  { name: "Studio clips", keys: [
    ["S", "Split at the playhead"], ["[ · ]", "Trim the start or the end to the playhead"], ["Ctrl+D", "Repeat the clip"], ["Delete", "Delete the clip"], ["M", "Mute the clip"],
    ["R", "Play it backwards"], ["X", "Crossfade with the next clip"], ["Esc", "Select nothing"],
  ] },
  { name: "Notes of a part", keys: [["Arrows", "Move over the grid"], ["Enter · Space", "Put a note or take it away"], ["Shift+← · →", "Make the note shorter or longer"], ["Shift+↑ · ↓", "Play it harder or softer"], ["Delete", "Take the note away"]] },
  { name: "Knobs and faders", keys: [["Drag · Shift+drag", "Turn, turn finely"], ["Arrows", "One step"], ["Page Up · Page Down", "A large step"], ["Double-click", "Back to the starting value"], ["Right-click", "Type a value"]] },
];
