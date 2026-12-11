// Clicks made before the page has hydrated. The page is painted from the server's HTML while its code is still
// loading (seconds on a slow link). A click on a control then is lost: before React listens there is no handler,
// and afterwards React tries to hydrate the clicked part at once and, when that part's code has not arrived yet,
// stops the event and drops it. This inline script (app/layout.tsx) watches clicks on controls from the document's
// capture phase, ahead of React's listener: a click React did not handle (it was not listening yet, or it stopped
// the event in that phase) is kept, and the control is clicked again once React listens and has hydrated it, until
// one click gets through (attempts at least 300 ms apart, for 10 s at most). A late menu's button (lib/late-menu.ts)
// is drawn again by the client in place of the server's, which React never hydrates and may let a click through
// without a handler: a click kept on it waits for its replacement and goes there.
// It relies on two names React DOM gives its expandos: `_reactListening…` on the document when its listeners are
// attached, and `__reactProps…` on each element it has hydrated.
// A native checkbox or radio (an `<input>`, whatever its role) flips itself before any handler runs. React keeps the
// flipped state when it hydrates and puts its own value back on the next render, so the click is lost, and a replay
// would flip it back. A click this script keeps on one has that flip cancelled: at once while React is not listening,
// or when React stops the event; a click React handles keeps its flip.

/** Controls whose early click is replayed; links work without React and are left alone. */
const EARLY_CONTROLS =
  'button,[role="button"],[role="checkbox"],[role="radio"],[role="switch"],[role="tab"],input[type="checkbox"],input[type="radio"]';

export const EARLY_CLICKS = `;(function(){var d=document,c,t,last=0,until=0;
function has(o,p){return Object.keys(o).some(function(k){return k.indexOf(p)===0})}
function stop(){clearInterval(t);t=0;c=null}
function again(x){var k=x.getAttribute("data-late-menu");return k?d.querySelector('[data-late-menu="'+k+'"]'):null}
function tick(){var now=Date.now();if(c&&!c.isConnected)c=again(c);if(!c||now>until)return stop();
if(!has(d,"_reactListening")||now-last<300)return;if((last||c.hasAttribute("data-late-menu"))&&!has(c,"__reactProps"))return;last=now;c.click()}
d.addEventListener("click",function(e){var x=e.target&&e.target.closest&&e.target.closest(${JSON.stringify(EARLY_CONTROLS)});if(!x)return;
var listening=has(d,"_reactListening"),blocked=0,sp=e.stopPropagation,flips=x.tagName==="INPUT";
if(listening&&has(x,"__reactProps")&&x!==c)return;
if(flips&&!listening)e.preventDefault();
e.stopPropagation=function(){if(e.eventPhase===1&&e.currentTarget===d){blocked=1;if(flips)e.preventDefault()}return sp.call(e)};
setTimeout(function(){if(listening&&!blocked){if(x===c)stop();return}
if(x!==c){c=x;last=0;until=Date.now()+10000}t=t||setInterval(tick,50)},0)},true)})();`;
