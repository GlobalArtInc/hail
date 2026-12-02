import { act, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState } from 'react';
import { describe, expect, it } from 'vitest';
import { expectNoViolations, renderElement } from '../test/render';
import { Button } from './Button';
import { Checkbox, SegmentedControl, Switch } from './Controls';
import { Dialog } from './Dialog';
import { DiffView } from './DiffView';
import { Badge, Banner, ErrorState, StatusDot, TableSkeleton } from './Display';
import { Pagination } from './Pagination';
import { Tabs } from './Panels';
import { SecretField } from './SecretField';
import { Select } from './Select';
import { DataTable } from './Table';
import type { Column } from './Table';
import { TextField } from './TextField';
import { ToastProvider, useToast } from './Toast';
import { problem } from '../api/errors';

interface DialogHostProps {
  role?: 'dialog' | 'alertdialog';
}

function DialogHost({ role }: DialogHostProps) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <Button
        onClick={() => {
          setOpen(true);
        }}
      >
        Open dialog
      </Button>
      {open ? (
        <Dialog
          title="Sample"
          role={role ?? 'dialog'}
          onClose={() => {
            setOpen(false);
          }}
          footer={
            <>
              <Button
                data-autofocus
                onClick={() => {
                  setOpen(false);
                }}
              >
                Cancel
              </Button>
              <Button variant="primary">Confirm</Button>
            </>
          }
        >
          <TextField label="Name" />
        </Dialog>
      ) : null}
    </>
  );
}

describe('Dialog', () => {
  it('is modal, focuses the safe button, traps Tab, closes on Escape and restores focus', async () => {
    const { user } = renderElement(<DialogHost role="alertdialog" />);
    const trigger = screen.getByRole('button', { name: 'Open dialog' });
    await user.click(trigger);
    const dialog = screen.getByRole('alertdialog', { name: 'Sample' });
    expect(dialog).toHaveAttribute('aria-modal', 'true');
    expect(dialog).toHaveAttribute('aria-describedby');
    const cancel = within(dialog).getByRole('button', { name: 'Cancel' });
    expect(cancel).toHaveFocus();
    await user.tab();
    expect(within(dialog).getByRole('button', { name: 'Confirm' })).toHaveFocus();
    await user.tab();
    expect(within(dialog).getByLabelText('Name')).toHaveFocus();
    await user.tab({ shift: true });
    await user.tab({ shift: true });
    expect(cancel).toHaveFocus();
    await user.tab({ shift: true });
    expect(within(dialog).getByLabelText('Name')).toHaveFocus();
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument();
    expect(trigger).toHaveFocus();
  });

  it('has a labelled close button on plain dialogs and no axe violations', async () => {
    const { user } = renderElement(<DialogHost />);
    await user.click(screen.getByRole('button', { name: 'Open dialog' }));
    const dialog = screen.getByRole('dialog', { name: 'Sample' });
    expect(within(dialog).getByRole('button', { name: 'Close' })).toBeInTheDocument();
    await expectNoViolations(document.body);
    await user.click(within(dialog).getByRole('button', { name: 'Close' }));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });
});

describe('SecretField', () => {
  it('is write-only: a password input that never puts its value in the markup', async () => {
    const typed: string[] = [];
    const { user, container } = renderElement(
      <SecretField
        label="New password"
        onValueChange={(value) => {
          typed.push(value);
        }}
      />,
    );
    const input = screen.getByLabelText<HTMLInputElement>('New password');
    await user.type(input, 'hunter2-hunter2');
    expect(input.value).toBe('hunter2-hunter2');
    expect(typed.at(-1)).toBe('hunter2-hunter2');
    expect(input.getAttribute('value')).toBeNull();
    expect(container.innerHTML).not.toContain('hunter2');
    expect(input).toHaveAttribute('type', 'password');
    expect(input).toHaveAttribute('autocomplete', 'new-password');
    expect(input).toHaveAttribute('spellcheck', 'false');
    expect(container.querySelector('button')).toBeNull();
    expect(container.querySelector('[title]')).toBeNull();
  });
});

describe('fields', () => {
  it('links hint and error to the control and marks it invalid', async () => {
    const { container } = renderElement(
      <TextField label="Domain" hint="Without https://" error="Enter a host name." />,
    );
    const input = screen.getByLabelText('Domain');
    expect(input).toHaveAttribute('aria-invalid', 'true');
    expect(input).toHaveAccessibleDescription('Without https:// Enter a host name.');
    expect(container.querySelector('[aria-live="polite"]')).toHaveTextContent('Enter a host name.');
    await expectNoViolations(container);
  });

  it('renders a select, a switch, a checkbox and a segmented control accessibly', async () => {
    const { container, user } = renderElement(
      <div>
        <Select label="Group" options={[{ value: 'a', label: 'A' }]} />
        <Switch
          label="Register"
          hint="Turn off for outbound-only."
          checked
          onCheckedChange={() => undefined}
        />
        <Checkbox label="Unassigned only" checked={false} onCheckedChange={() => undefined} />
        <SegmentedControl
          name="t"
          label="Transport"
          options={[
            { value: 'udp', label: 'UDP' },
            { value: 'tls', label: 'TLS' },
          ]}
          value="tls"
          onValueChange={() => undefined}
        />
      </div>,
    );
    expect(screen.getByRole('switch', { name: 'Register' })).toBeChecked();
    expect(screen.getByRole('radiogroup', { name: 'Transport' })).toBeInTheDocument();
    expect(screen.getByRole('radio', { name: 'TLS' })).toBeChecked();
    await user.tab();
    expect(screen.getByRole('combobox', { name: 'Group' })).toHaveFocus();
    await expectNoViolations(container);
  });
});

interface Row {
  id: string;
  name: string;
  count: number;
}

describe('DataTable', () => {
  const columns: Column<Row>[] = [
    { id: 'name', header: 'Name', primary: true, sorted: 'ascending', cell: (row) => row.name },
    { id: 'count', header: 'Count', numeric: true, cell: (row) => row.count },
    {
      id: 'actions',
      header: 'Actions',
      actions: true,
      cell: () => <Button size="sm">Edit</Button>,
    },
  ];

  it('renders a table that turns into cards below 720 px (class and data-label hooks)', async () => {
    const { container } = renderElement(
      <DataTable
        label="Things"
        rows={[{ id: '1', name: 'One', count: 3 }]}
        rowKey={(row) => row.id}
        columns={columns}
        selectedKey="1"
      />,
    );
    const table = screen.getByRole('table', { name: 'Things' });
    expect(table).toHaveClass('table-cards');
    expect(within(table).getByRole('columnheader', { name: 'Name' })).toHaveAttribute(
      'aria-sort',
      'ascending',
    );
    const count = within(table).getByText('3');
    expect(count).toHaveAttribute('data-label', 'Count');
    expect(count).toHaveClass('num');
    expect(within(table).getByText('One').closest('td')).toHaveClass('cell-primary');
    expect(within(table).getByText('One').closest('td')).not.toHaveAttribute('data-label');
    expect(within(table).getByText('One').closest('tr')).toHaveClass('row-selected');
    await expectNoViolations(container);
  });
});

describe('Pagination', () => {
  it('announces the range and disables unavailable directions', async () => {
    const { user } = renderElement(
      <Pagination
        summary="1–10 of 12"
        hasPrevious={false}
        hasNext
        onPrevious={() => undefined}
        onNext={() => undefined}
      />,
    );
    expect(screen.getByRole('status')).toHaveTextContent('1–10 of 12');
    expect(screen.getByRole('button', { name: /Previous/ })).toBeDisabled();
    await user.click(screen.getByRole('button', { name: /Next/ }));
    expect(screen.getByRole('navigation', { name: 'Pagination' })).toBeInTheDocument();
  });
});

describe('states', () => {
  it('uses alert for blocking errors and status for notices', () => {
    renderElement(
      <div>
        <Banner tone="danger" role="alert" title="Failed">
          Body
        </Banner>
        <Banner tone="success" role="status">
          Saved
        </Banner>
        <ErrorState
          title="Couldn't load"
          error={problem(503, 'service_unavailable', { request_id: 'R1' })}
          onRetry={() => undefined}
        />
      </div>,
    );
    expect(screen.getAllByRole('alert')).toHaveLength(2);
    expect(screen.getByRole('status')).toHaveTextContent('Saved');
    expect(screen.getByText('Error service_unavailable · request R1')).toBeInTheDocument();
  });

  it('never tells state by colour alone', () => {
    renderElement(
      <div>
        <StatusDot tone="success" label="Registered" />
        <Badge tone="danger" icon="lock">
          Locked out
        </Badge>
      </div>,
    );
    expect(screen.getByText('Registered')).toBeInTheDocument();
    expect(screen.getByText('Locked out')).toBeInTheDocument();
  });

  it('shows skeleton rows with a status text and aria-busy', () => {
    const { container } = renderElement(
      <TableSkeleton label="Loading users" columns={3} rows={2} />,
    );
    expect(screen.getByRole('status')).toHaveTextContent('Loading users');
    expect(container.querySelector('[aria-busy="true"]')).not.toBeNull();
    expect(container.querySelectorAll('tbody tr')).toHaveLength(2);
  });

  it('shows a busy button as disabled with aria-busy', () => {
    renderElement(<Button busy>Save</Button>);
    const button = screen.getByRole('button', { name: 'Save' });
    expect(button).toBeDisabled();
    expect(button).toHaveAttribute('aria-busy', 'true');
  });
});

describe('DiffView', () => {
  it('shows before and after and formats non-string values', () => {
    renderElement(
      <DiffView
        rows={[
          { field: 'srtp', before: 'optional', after: 'required' },
          { field: 'ca_pins', before: [], after: ['sha256:abc'] },
          { field: 'allow_self_signed', before: true, after: false },
        ]}
      />,
    );
    const table = screen.getByRole('table', { name: 'Changes' });
    expect(within(table).getByText('[]')).toBeInTheDocument();
    expect(within(table).getByText('["sha256:abc"]')).toBeInTheDocument();
    expect(within(table).getByText('true')).toBeInTheDocument();
    expect(within(table).getByRole('columnheader', { name: 'After' })).toBeInTheDocument();
  });

  it('says so when no field changed', () => {
    renderElement(<DiffView rows={[]} />);
    expect(screen.getByText('No field changes were recorded for this event.')).toBeInTheDocument();
  });
});

describe('Tabs', () => {
  it('moves selection with the arrow keys', async () => {
    function Host() {
      const [selected, setSelected] = useState('a');
      return (
        <>
          <Tabs
            label="Sections"
            panelId="panel"
            tabs={[
              { id: 'a', label: 'First' },
              { id: 'b', label: 'Second' },
            ]}
            selected={selected}
            onSelect={setSelected}
          />
          <div id="panel" role="tabpanel">
            {selected}
          </div>
        </>
      );
    }
    const { user } = renderElement(<Host />);
    await user.tab();
    expect(screen.getByRole('tab', { name: 'First' })).toHaveFocus();
    await user.keyboard('{ArrowRight}');
    expect(screen.getByRole('tab', { name: 'Second' })).toHaveAttribute('aria-selected', 'true');
  });
});

describe('Toast', () => {
  it('announces a message politely and can be dismissed', async () => {
    function Host() {
      const toast = useToast();
      return (
        <Button
          onClick={() => {
            toast.show('Saved it');
          }}
        >
          Go
        </Button>
      );
    }
    render(
      <ToastProvider>
        <Host />
      </ToastProvider>,
    );
    const user = userEvent.setup();
    await act(async () => {
      await user.click(screen.getByRole('button', { name: 'Go' }));
    });
    const region = screen.getByRole('status');
    expect(region).toHaveAttribute('aria-live', 'polite');
    expect(within(region).getByText('Saved it')).toBeInTheDocument();
    await user.click(within(region).getByRole('button', { name: 'Dismiss' }));
    expect(within(region).queryByText('Saved it')).not.toBeInTheDocument();
  });
});
