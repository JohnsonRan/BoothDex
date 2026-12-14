// Component-library strings the site words its own way, laid over the library's catalogue (componentCatalogue,
// server-data.ts). Key names and the shortcut format follow each locale's Microsoft style guide; the rest keeps the
// site's own vocabulary ("你" in zh, "불러오는 중" and "더 보기" in ko). astryx-wording.test.ts fails when a key leaves
// the library or the library adopts the same wording, so an entry that no longer changes anything goes.

export const ASTRYX_WORDING: Record<
  "zh" | "ja" | "ko",
  Record<string, string>
> = {
  zh: {
    "@astryx.kbd.key.backspace": "Backspace",
    "@astryx.kbd.key.down": "向下键",
    "@astryx.kbd.key.escape": "Esc",
    "@astryx.kbd.key.left": "向左键",
    "@astryx.kbd.key.right": "向右键",
    "@astryx.kbd.key.up": "向上键",
    "@astryx.kbd.shortcut": "{shortcut}+{key}",
    "@astryx.tokenizer.discardChangesDescription":
      "你对 {label} 的更改尚未保存。",
  },
  ja: {
    "@astryx.kbd.key.backspace": "BackSpace",
    "@astryx.kbd.key.control": "Ctrl",
    "@astryx.kbd.key.down": "下方向キー",
    "@astryx.kbd.key.escape": "Esc",
    "@astryx.kbd.key.left": "左方向キー",
    "@astryx.kbd.key.right": "右方向キー",
    "@astryx.kbd.key.up": "上方向キー",
    "@astryx.kbd.shortcut": "{shortcut}+{key}",
  },
  ko: {
    "@astryx.kbd.key.control": "Ctrl",
    "@astryx.kbd.key.escape": "Esc",
    "@astryx.kbd.shortcut": "{shortcut}+{key}",
    "@astryx.lightbox.captionMore": "더 보기",
    "@astryx.switch.loading": "불러오는 중",
  },
};
