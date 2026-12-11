// Typesetting for the copy table's plain text: a straight apostrophe
// inside a word becomes a typographic one, and a pair of straight double
// quotes becomes curly quotes, as Typst already sets them in the prose.
// The words do not change.
export const smart = (s: string) =>
  s.replace(/(\p{L})'(\p{L})/gu, '$1’$2').replace(/"([^"]+)"/g, '“$1”');

// A query word such as "?agent" may not break after its question mark:
// a word joiner (U+2060) follows the mark. Only text between tags changes.
export const keep = (html: string) =>
  html.replace(/>([^<]*)</g, (_m, t: string) => '>' + t.replace(/(^|[\s(])\?(?=\w)/g, '$1?⁠') + '<');

// A label from the data, such as an area name or a column name, in
// sentence case: the first letter up. The words do not change, and a name
// that is cased on purpose, such as iPad, stays as it is.
export const cap = (s: string) => (!s || /^\p{Ll}+\p{Lu}/u.test(s) ? s : s.charAt(0).toUpperCase() + s.slice(1));

const escape = (s: string) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');

// Plain text as HTML, with the code in it set as code: an API name such as
// host::ink(), inp.touches or Gpu::webcam(), and a query such as
// ?presenter. Every other word stays plain text.
export const codeify = (text: string) =>
  escape(smart(text)).replace(/(\?[a-z][\w-]*|[A-Za-z_][\w]*(?:::|\.)[A-Za-z_][\w.:]*(?:\(\))?|[A-Za-z_]\w*\(\))/g, '<code>$1</code>');
