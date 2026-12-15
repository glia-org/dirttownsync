/* UI icons: Phosphor Icons (MIT, @phosphor-icons/core), 256-unit grid, filled outlines in currentColor.
   Bold everywhere in the app; Regular only for the window caption glyphs (thin, as Windows draws them);
   Duotone for the site flag, whose pennant takes the accent colour. Only the files imported here end up in the bundle. */
import worlds from '@phosphor-icons/core/bold/mountains-bold.svg?raw';
import crew from '@phosphor-icons/core/bold/users-bold.svg?raw';
import settings from '@phosphor-icons/core/bold/gear-six-bold.svg?raw';
import check from '@phosphor-icons/core/bold/check-bold.svg?raw';
import checkc from '@phosphor-icons/core/bold/check-circle-bold.svg?raw';
import up from '@phosphor-icons/core/bold/arrow-up-bold.svg?raw';
import down from '@phosphor-icons/core/bold/arrow-down-bold.svg?raw';
import clock from '@phosphor-icons/core/bold/clock-bold.svg?raw';
import pc from '@phosphor-icons/core/bold/desktop-bold.svg?raw';
import pad from '@phosphor-icons/core/bold/game-controller-bold.svg?raw';
import fork from '@phosphor-icons/core/bold/git-fork-bold.svg?raw';
import share from '@phosphor-icons/core/bold/share-network-bold.svg?raw';
import copy from '@phosphor-icons/core/bold/copy-bold.svg?raw';
import renew from '@phosphor-icons/core/bold/arrows-clockwise-bold.svg?raw';
import cloud from '@phosphor-icons/core/bold/cloud-bold.svg?raw';
import folder from '@phosphor-icons/core/bold/folder-bold.svg?raw';
import warn from '@phosphor-icons/core/bold/warning-bold.svg?raw';
import info from '@phosphor-icons/core/bold/info-bold.svg?raw';
import chev from '@phosphor-icons/core/bold/caret-right-bold.svg?raw';
import back from '@phosphor-icons/core/bold/arrow-left-bold.svg?raw';
import pencil from '@phosphor-icons/core/bold/pencil-simple-bold.svg?raw';
import ext from '@phosphor-icons/core/bold/arrow-square-out-bold.svg?raw';
import puzzle from '@phosphor-icons/core/bold/puzzle-piece-bold.svg?raw';
import pcoff from '@phosphor-icons/core/bold/plugs-bold.svg?raw';
import personx from '@phosphor-icons/core/bold/user-minus-bold.svg?raw';
import manager from '@phosphor-icons/core/bold/user-gear-bold.svg?raw';
import close from '@phosphor-icons/core/bold/x-bold.svg?raw';
import plus from '@phosphor-icons/core/bold/plus-bold.svg?raw';
import map from '@phosphor-icons/core/bold/map-trifold-bold.svg?raw';
import power from '@phosphor-icons/core/bold/power-bold.svg?raw';
import restore from '@phosphor-icons/core/bold/clock-counter-clockwise-bold.svg?raw';
import invite from '@phosphor-icons/core/bold/envelope-simple-bold.svg?raw';
import trash from '@phosphor-icons/core/bold/trash-bold.svg?raw';
import steam from '@phosphor-icons/core/bold/steam-logo-bold.svg?raw';
import lang from '@phosphor-icons/core/bold/translate-bold.svg?raw';
import hand from '@phosphor-icons/core/bold/hand-grabbing-bold.svg?raw';
import prohibit from '@phosphor-icons/core/bold/prohibit-bold.svg?raw';
import signout from '@phosphor-icons/core/bold/sign-out-bold.svg?raw';
import report from '@phosphor-icons/core/bold/chat-text-bold.svg?raw';
import feedback from '@phosphor-icons/core/bold/chat-circle-text-bold.svg?raw';
import bug from '@phosphor-icons/core/bold/bug-bold.svg?raw';
import shield from '@phosphor-icons/core/bold/shield-check-bold.svg?raw';
import peg from '@phosphor-icons/core/duotone/flag-pennant-duotone.svg?raw';
import winmin from '@phosphor-icons/core/regular/minus.svg?raw';
import winmax from '@phosphor-icons/core/regular/square.svg?raw';
import winclose from '@phosphor-icons/core/regular/x.svg?raw';

// Keep only the shapes; Icon.svelte draws the <svg> around them. The duotone layer gets a class so CSS can colour it.
const inner = (svg: string) => svg.replace(/^\s*<svg[^>]*>|<\/svg>\s*$/g, '').replace(/ opacity="0\.2"/g, ' class="duo"');

const raw: Record<string, string> = {
  worlds, crew, settings, check, checkc, up, down, clock, pc, pad, fork, share, copy, renew, cloud, folder, warn, info, chev, back,
  pencil, ext, puzzle, pcoff, personx, manager, close, plus, map, power, restore, trash, invite, steam, lang, hand, prohibit, signout, report, feedback, bug, shield, peg, winmin, winmax, winclose
};

export const IP: Record<string, string> = Object.fromEntries(Object.entries(raw).map(([k, v]) => [k, inner(v)]));
