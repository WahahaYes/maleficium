// MenuBar.tsx — expandable top menus (File/Edit/Selection/View/Tools/Help).
//
// Renders section titles + open menu only; commands are data (no
// per-command components). `checked` = radio/toggle state; `children` =
// nested submenu (one level). A divider separates top-level rows of
// different groups.

import { useState } from 'react';
import { flushSync } from 'react-dom';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Divider from '@mui/material/Divider';
import Menu from '@mui/material/Menu';
import MenuItem from '@mui/material/MenuItem';
import ListItemText from '@mui/material/ListItemText';
import Typography from '@mui/material/Typography';
import CheckIcon from '@mui/icons-material/Check';
import ChevronRightIcon from '@mui/icons-material/ChevronRight';
import type { MenuCommand, MenuSection } from '../lib/commands';
import { typeScale } from '../lib/theme';

/** A row's contents: check slot, label, then the chevron (submenu parent) or accelerator. */
function RowContent({ c, submenu = false }: { c: MenuCommand; submenu?: boolean }) {
  return (
    <>
      {c.checked != null ? (
        c.checked ? (
          <CheckIcon fontSize="small" />
        ) : (
          <Box sx={{ width: 20 }} />
        )
      ) : null}
      <ListItemText title={c.label} slotProps={{ primary: { noWrap: true } }}>
        {c.label}
      </ListItemText>
      {submenu ? (
        <ChevronRightIcon fontSize="small" color="action" />
      ) : c.accelerator ? (
        <Typography
          variant="caption"
          color="text.secondary"
          sx={{ ml: 3, fontFamily: typeScale.uiMonoFamily }}
        >
          {c.accelerator}
        </Typography>
      ) : null}
    </>
  );
}

/** Plain actions are menuitem; a boolean `checked` makes a radio in a submenu, a checkbox at top level. */
function itemRole(c: MenuCommand, inSubmenu: boolean) {
  if (c.checked === undefined) return 'menuitem';
  return inSubmenu ? 'menuitemradio' : 'menuitemcheckbox';
}

function Row({
  c,
  onPick,
  dividerBefore = false,
}: {
  c: MenuCommand;
  onPick: (c: MenuCommand) => void;
  /** Draw a divider above the row (it starts a new group). */
  dividerBefore?: boolean;
}) {
  const [subAnchor, setSubAnchor] = useState<HTMLElement | null>(null);
  const subOpen = subAnchor != null;

  if (c.children && c.children.length > 0) {
    return (
      <>
        {dividerBefore ? <Divider /> : null}
        <MenuItem
          role="menuitem"
          aria-haspopup="menu"
          aria-expanded={subOpen}
          disabled={!c.enabled}
          onClick={(e) => setSubAnchor(e.currentTarget)}
          onMouseEnter={(e) => {
            if (c.enabled) setSubAnchor(e.currentTarget);
          }}
        >
          <RowContent c={c} submenu />
        </MenuItem>
        <Menu
          open={subOpen && c.enabled}
          anchorEl={subAnchor}
          anchorOrigin={{ vertical: 'top', horizontal: 'right' }}
          onClose={() => setSubAnchor(null)}
          slotProps={{ list: { role: 'menu', 'aria-label': c.label } }}
        >
          {c.children.map((k, i) => (
            <MenuItem
              key={`${k.id}-${i}`}
              role={itemRole(k, true)}
              aria-checked={k.checked ?? undefined}
              disabled={!k.enabled}
              onClick={() => {
                setSubAnchor(null);
                onPick(k);
              }}
            >
              <RowContent c={k} />
            </MenuItem>
          ))}
        </Menu>
      </>
    );
  }

  return (
    <>
      {dividerBefore ? <Divider /> : null}
      <MenuItem
        role={itemRole(c, false)}
        aria-checked={c.checked ?? undefined}
        disabled={!c.enabled}
        onClick={() => onPick(c)}
      >
        <RowContent c={c} />
      </MenuItem>
    </>
  );
}

export default function MenuBar({
  sections,
  status,
}: {
  sections: MenuSection[];
  /** Right-side cluster (the compile button). */
  status?: React.ReactNode;
}) {
  const [openId, setOpenId] = useState<string | null>(null);
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);

  const open = (id: string, el: HTMLElement) => {
    setOpenId(id);
    setAnchor(el);
  };
  const close = () => {
    setOpenId(null);
    setAnchor(null);
  };
  const pick = (c: MenuCommand) => {
    // An open menu takes back any focus that the command gives away.
    flushSync(close);
    void c.run?.();
  };

  return (
    <Box
      sx={{
        display: 'flex',
        alignItems: 'center',
        height: 32,
        flexShrink: 0,
        borderBottom: 1,
        borderColor: 'divider',
        px: 0.5,
        backgroundColor: 'background.paper',
      }}
      role="menubar"
      aria-label="Application"
    >
      {sections.map((s) => (
        <Box key={s.id}>
          <Button
            size="small"
            aria-haspopup="menu"
            aria-expanded={openId === s.id}
            onClick={(e) => (openId === s.id ? close() : open(s.id, e.currentTarget))}
            onMouseEnter={(e) => {
              if (openId != null && openId !== s.id) open(s.id, e.currentTarget);
            }}
            sx={{ minWidth: 0, textTransform: 'none' }}
          >
            {s.title}
          </Button>
          <Menu
            open={openId === s.id}
            anchorEl={anchor}
            onClose={close}
            slotProps={{ list: { role: 'menu', 'aria-label': s.title } }}
          >
            {s.commands
              .filter((c) => c.visible !== false)
              .map((c, i, shown) => (
                <Row
                  key={c.id}
                  c={c}
                  onPick={pick}
                  dividerBefore={i > 0 && c.group !== shown[i - 1].group}
                />
              ))}
          </Menu>
        </Box>
      ))}
      <Box sx={{ flex: 1 }} />
      {status}
    </Box>
  );
}
