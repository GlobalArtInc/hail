import { useState } from 'react';
import { useSearchParams } from 'react-router';
import type {
  AutoUpdate,
  Codec,
  EffectivePolicy,
  ManualAccounts,
  PolicyKey,
  PolicyLayer,
  PolicyLayerInput,
  PolicyScope,
  PolicyTarget,
  User,
} from '../api/contract';
import { useApi } from '../app/ApiProvider';
import { Button, IconButton } from '../components/Button';
import { LayerTabs } from '../components/Controls';
import { Banner, CardSkeleton, EmptyState, ErrorState, PageHead } from '../components/Display';
import { ErrorBanner } from '../components/ErrorBanner';
import { Icon } from '../components/Icon';
import { Select } from '../components/Select';
import type { SelectOption } from '../components/Select';
import { TextField } from '../components/TextField';
import { useToast } from '../components/Toast';
import { formatList } from '../format';
import { useAction } from '../hooks/useAction';
import { useLoadMore } from '../hooks/useLoadMore';
import { usePageTitle } from '../hooks/usePageTitle';
import { useUnsavedChanges } from '../hooks/useUnsavedChanges';
import { parseChoice } from '../hooks/useUrlState';
import { useResource } from '../hooks/useResource';
import { t } from '../i18n';
import type { MessageKey } from '../i18n';
import { validatePolicySettings } from '../validation/rules';
import {
  MANUAL_OPTIONS,
  POLICY_ROWS,
  UPDATE_OPTIONS,
  isOverridden,
  isRowLocked,
  lockedAbove,
  sourceOf,
  withEffectiveOverride,
  withRowLock,
  withoutRow,
} from './policyRows';
import type { PolicyRow } from './policyRows';

type LayerType = 'org' | 'group' | 'user';

const CODEC_KEYS: Record<Codec, MessageKey> = {
  opus: 'console.policies.codec.opus',
  g722: 'console.policies.codec.g722',
  pcmu: 'console.policies.codec.pcmu',
  pcma: 'console.policies.codec.pcma',
};

const MANUAL_KEYS: Record<ManualAccounts, MessageKey> = {
  allow: 'console.policies.manual.allow',
  deny: 'console.policies.manual.deny',
  allow_domains: 'console.policies.manual.domains',
  view_only: 'console.policies.manual.view_only',
};

const UPDATE_KEYS: Record<AutoUpdate, MessageKey> = {
  auto: 'console.policies.update.auto',
  ask: 'console.policies.update.ask',
  paused: 'console.policies.update.paused',
};

function scopeName(scope: PolicyScope): string {
  return scope.type === 'org' ? t('console.policies.layer.org_name') : scope.name;
}

interface NumberCellProps {
  label: string;
  value: number | null;
  disabled: boolean;
  placeholder?: string;
  unit?: string;
  widthClass: string;
  allowEmpty: boolean;
  onCommit: (value: number | null) => void;
  onValidity: (valid: boolean) => void;
}

function NumberCell({
  label,
  value,
  disabled,
  placeholder,
  unit,
  widthClass,
  allowEmpty,
  onCommit,
  onValidity,
}: NumberCellProps) {
  const [text, setText] = useState(value === null ? '' : String(value));
  const [invalid, setInvalid] = useState(false);
  const change = (next: string): void => {
    setText(next);
    const trimmed = next.trim();
    if (trimmed === '' && allowEmpty) {
      setInvalid(false);
      onValidity(true);
      onCommit(null);
      return;
    }
    const parsed = Number(trimmed);
    const valid = trimmed !== '' && Number.isInteger(parsed) && parsed >= 1;
    setInvalid(!valid);
    onValidity(valid);
    if (valid) {
      onCommit(parsed);
    }
  };
  return (
    <div className="grid-gap-1">
      <div className="row">
        <input
          className={`input num ${widthClass}`}
          inputMode="numeric"
          aria-label={label}
          aria-invalid={invalid ? 'true' : undefined}
          placeholder={placeholder}
          disabled={disabled}
          value={text}
          onChange={(event) => {
            change(event.target.value);
          }}
        />
        {unit === undefined ? null : <span>{unit}</span>}
      </div>
      {invalid ? (
        <p className="error-text" role="alert">
          <Icon name="circle-alert" size="sm" />
          <span>{t('console.policies.value.invalid')}</span>
        </p>
      ) : null}
    </div>
  );
}

interface RowViewProps {
  row: PolicyRow;
  layerType: LayerType;
  scope: PolicyScope;
  draft: PolicyLayerInput;
  effective: EffectivePolicy;
  onDraft: (next: PolicyLayerInput) => void;
  onValidity: (rowId: string, valid: boolean) => void;
}

function RowView({ row, layerType, scope, draft, effective, onDraft, onValidity }: RowViewProps) {
  const overridden = isOverridden(row, draft.settings);
  const blockedBy = lockedAbove(row, effective, scope);
  const editable = layerType === 'org' ? blockedBy === null : overridden && blockedBy === null;
  const inherited = layerType !== 'org' && !overridden;
  const title = t(row.title);
  const setKey = (changes: Partial<PolicyLayerInput['settings']>): void => {
    onDraft({ ...draft, settings: { ...draft.settings, ...changes } });
  };
  const current = <K extends PolicyKey>(key: K): EffectivePolicy[K]['value'] =>
    (draft.settings[key] as EffectivePolicy[K]['value'] | undefined) ?? effective[key].value;
  const numberKey = `${row.id}|${overridden ? 'own' : `inh|${String(effective[row.keys[0] ?? 'offline_grace_days'].value)}`}`;

  let control = null;
  if (row.control === 'manual') {
    control = (
      <Select
        label={title}
        hideLabel
        disabled={!editable}
        hint={
          current('manual_accounts') === 'view_only'
            ? t('console.policies.manual.view_only.hint')
            : undefined
        }
        value={current('manual_accounts')}
        onChange={(event) => {
          const chosen = parseChoice(event.target.value, MANUAL_OPTIONS);
          if (chosen !== undefined) {
            setKey({ manual_accounts: chosen });
          }
        }}
        options={MANUAL_OPTIONS.map((option) => ({ value: option, label: t(MANUAL_KEYS[option]) }))}
      />
    );
  } else if (row.control === 'switch') {
    const on = current('srtp_required');
    control = (
      <label className="row">
        <input
          className="switch"
          type="checkbox"
          role="switch"
          aria-label={title}
          disabled={!editable}
          checked={on}
          onChange={(event) => {
            setKey({ srtp_required: event.target.checked });
          }}
        />
        <span>{on ? t('console.common.on') : t('console.common.off')}</span>
      </label>
    );
  } else if (row.control === 'days') {
    const key =
      row.keys[0] === 'session_lifetime_days' ? 'session_lifetime_days' : 'offline_grace_days';
    control = (
      <NumberCell
        key={numberKey}
        label={title}
        value={current(key)}
        disabled={!editable}
        unit={t('console.common.days')}
        widthClass="w-88"
        allowEmpty={false}
        onValidity={(valid) => {
          onValidity(row.id, valid);
        }}
        onCommit={(value) => {
          if (value !== null) {
            setKey({ [key]: value });
          }
        }}
      />
    );
  } else if (row.control === 'count') {
    const value = current('max_accounts');
    control = (
      <NumberCell
        key={numberKey}
        label={title}
        value={value === NO_ACCOUNT_LIMIT ? null : value}
        disabled={!editable}
        placeholder={t('console.policies.unlimited')}
        widthClass="w-120"
        allowEmpty
        onValidity={(valid) => {
          onValidity(row.id, valid);
        }}
        onCommit={(next) => {
          setKey({ max_accounts: next ?? NO_ACCOUNT_LIMIT });
        }}
      />
    );
  } else if (row.control === 'codecs') {
    const codecs: Codec[] = current('codecs.desktop.audio');
    const move = (index: number, step: -1 | 1): void => {
      const next = [...codecs];
      const other = next[index + step];
      const self = next[index];
      if (other === undefined || self === undefined) {
        return;
      }
      next[index] = other;
      next[index + step] = self;
      setKey({ 'codecs.desktop.audio': next });
    };
    control = (
      <ol className="codec-list" aria-label={title}>
        {codecs.map((codec, index) => (
          <li key={codec}>
            <span className="pos">{index + 1}</span>
            <span className="name">{t(CODEC_KEYS[codec])}</span>
            <IconButton
              icon="sort-asc"
              label={t('console.common.move_up')}
              disabled={!editable || index === 0}
              onClick={() => {
                move(index, -1);
              }}
            />
            <IconButton
              icon="sort-desc"
              label={t('console.common.move_down')}
              disabled={!editable || index === codecs.length - 1}
              onClick={() => {
                move(index, 1);
              }}
            />
          </li>
        ))}
      </ol>
    );
  } else {
    const versions = current('allowed_versions');
    const versionsInvalid =
      validatePolicySettings({ allowed_versions: versions }).length > 0 && editable;
    control = (
      <div className="grid-gap-2">
        <Select
          label={title}
          hideLabel
          disabled={!editable}
          value={current('auto_update')}
          onChange={(event) => {
            const chosen = parseChoice(event.target.value, UPDATE_OPTIONS);
            if (chosen !== undefined) {
              setKey({ auto_update: chosen });
            }
          }}
          options={UPDATE_OPTIONS.map((option) => ({
            value: option,
            label: t(UPDATE_KEYS[option]),
          }))}
        />
        <TextField
          mono
          label={t('console.policies.update.range')}
          hideLabel
          disabled={!editable}
          value={versions}
          error={versionsInvalid ? t('console.policies.versions.invalid') : undefined}
          onChange={(event) => {
            setKey({ allowed_versions: event.target.value });
            onValidity(
              `${row.id}-versions`,
              validatePolicySettings({ allowed_versions: event.target.value }).length === 0,
            );
          }}
        />
      </div>
    );
  }

  const source = sourceOf(row, effective);
  const sourceText =
    source.type === 'default' ? t('console.policies.source.default') : scopeName(source);

  let sourceCell;
  if (blockedBy !== null) {
    sourceCell = (
      <span>{t('console.policies.source.locked', { layer: scopeName(blockedBy) })}</span>
    );
  } else if (overridden) {
    sourceCell =
      layerType === 'org' ? (
        <span>{t('console.policies.source.here')}</span>
      ) : (
        <>
          <span className="badge badge-accent justify-self-start">
            {t('console.policies.source.override', { layer: scopeName(scope) })}
          </span>
          <Button
            size="sm"
            variant="ghost"
            className="justify-self-start"
            onClick={() => {
              onDraft(withoutRow(row, draft));
              onValidity(row.id, true);
            }}
          >
            {t('console.policies.reset')}
          </Button>
        </>
      );
  } else {
    sourceCell =
      layerType === 'org' ? (
        <span>{t('console.policies.source.default')}</span>
      ) : (
        <>
          <span>{t('console.policies.source.inherited', { layer: sourceText })}</span>
          <Button
            size="sm"
            className="justify-self-start"
            onClick={() => {
              onDraft(withEffectiveOverride(row, draft, effective));
            }}
          >
            {t('console.policies.override')}
          </Button>
        </>
      );
  }

  const showLock =
    blockedBy === null && layerType !== 'user' && (layerType === 'org' || overridden);
  const lockCell =
    blockedBy !== null ? (
      <span className="badge">
        <Icon name="lock" size="sm" />
        {t('console.policies.locked_above')}
      </span>
    ) : showLock ? (
      <label className="row gap-1">
        <input
          className="switch"
          type="checkbox"
          role="switch"
          aria-label={`${t('console.policies.lock')}: ${title}`}
          checked={isRowLocked(row, draft.locked_keys)}
          onChange={(event) => {
            onDraft({
              ...draft,
              locked_keys: withRowLock(row, draft.locked_keys, event.target.checked),
            });
          }}
        />
        <span>{t('console.policies.lock')}</span>
      </label>
    ) : null;

  return (
    <div className={inherited || blockedBy !== null ? 'policy inherited' : 'policy'}>
      <div className="policy-head">
        <strong>{title}</strong>
        <code>{row.code}</code>
        <p>{t(row.description)}</p>
      </div>
      <div className="policy-value">{control}</div>
      <div className="policy-source">{sourceCell}</div>
      <div className="policy-lock">{lockCell}</div>
    </div>
  );
}

interface PolicyEditorProps {
  target: PolicyTarget;
  layerType: LayerType;
  layer: PolicyLayer;
  emptyName: string | null;
  onSaved: () => void;
}

function PolicyEditor({ target, layerType, layer, emptyName, onSaved }: PolicyEditorProps) {
  const api = useApi();
  const toast = useToast();
  const initial: PolicyLayerInput = { settings: layer.settings, locked_keys: layer.locked_keys };
  const [draft, setDraft] = useState<PolicyLayerInput>(initial);
  const [expanded, setExpanded] = useState(false);
  const [invalidRows, setInvalidRows] = useState<ReadonlySet<string>>(new Set());
  const save = useAction(api.putPolicy.bind(api));
  const targetKey = `${target.type}|${target.id ?? ''}`;
  const preview = useResource(
    `preview|${targetKey}|${JSON.stringify(draft)}`,
    () => api.previewPolicy(target, draft),
    { keepPrevious: true },
  );
  const effective = preview.data?.effective ?? layer.effective;
  const ignored = preview.data?.ignored ?? layer.ignored;
  const dirty = JSON.stringify(draft) !== JSON.stringify(initial);
  const guard = useUnsavedChanges(dirty);

  const setValidity = (rowId: string, valid: boolean): void => {
    setInvalidRows((current) => {
      const next = new Set(current);
      if (valid) {
        next.delete(rowId);
      } else {
        next.add(rowId);
      }
      return next;
    });
  };

  const submit = (): void => {
    void save.run(target, draft, layer.etag).then((result) => {
      if (result !== undefined) {
        toast.show(t('console.policies.saved'));
        onSaved();
      }
    });
  };

  const hasOverrides = Object.keys(layer.settings).length > 0;
  if (layerType !== 'org' && !hasOverrides && !expanded && !dirty && emptyName !== null) {
    return (
      <EmptyState
        icon="sliders"
        title={t('console.policies.empty.title', { name: emptyName })}
        body={t('console.policies.empty.body')}
        actions={
          <Button
            variant="primary"
            icon="plus"
            onClick={() => {
              setExpanded(true);
            }}
          >
            {t('console.policies.add_override')}
          </Button>
        }
      />
    );
  }

  return (
    <>
      {ignored.length > 0 ? (
        <Banner tone="warning" role="status" className="mb-4">
          <span>
            {t('console.policies.lock_ignored', {
              keys: ignored.map((item) => item.key).join(', '),
            })}
          </span>
        </Banner>
      ) : null}
      <div className="card">
        <div className="policy-colhead">
          <span>{t('console.policies.col.setting')}</span>
          <span>{t('console.policies.col.value')}</span>
          <span>{t('console.policies.col.source')}</span>
          <span>{t('console.policies.col.lock')}</span>
        </div>
        {POLICY_ROWS.map((row) => (
          <RowView
            key={row.id}
            row={row}
            layerType={layerType}
            scope={layer.scope}
            draft={draft}
            effective={effective}
            onDraft={setDraft}
            onValidity={setValidity}
          />
        ))}
      </div>
      {save.error === null ? null : (
        <ErrorBanner
          error={save.error}
          title={t('console.policies.title')}
          className="mt-5"
          onReload={onSaved}
        />
      )}
      <div className="form-actions">
        {dirty ? <span className="hint flex-1">{t('console.policies.unsaved')}</span> : null}
        <Button
          onClick={() => {
            setDraft(initial);
            setInvalidRows(new Set());
            save.clear();
          }}
          disabled={!dirty}
        >
          {t('console.common.cancel')}
        </Button>
        <Button
          variant="primary"
          busy={save.busy}
          disabled={
            !dirty || invalidRows.size > 0 || validatePolicySettings(draft.settings).length > 0
          }
          onClick={submit}
        >
          {t('console.common.save')}
        </Button>
      </div>
      {guard.dialog}
    </>
  );
}

const SUBJECT_PAGE = 100;
const NO_ACCOUNT_LIMIT = 0;

function nonEmpty(value: string | null): string | undefined {
  return value === null || value === '' ? undefined : value;
}

function withSelected(
  options: readonly SelectOption[],
  id: string | undefined,
  name: string | null,
): readonly SelectOption[] {
  if (id === undefined || options.some((option) => option.value === id)) {
    return options;
  }
  return [{ value: id, label: name ?? id }, ...options];
}

function userLayersText(user: User | undefined): string {
  const names = [
    t('console.policies.layer.org_name'),
    ...(user?.groups ?? []).map((group) => group.name),
  ];
  return formatList(names);
}

export function PoliciesPage() {
  usePageTitle(t('console.policies.title'));
  const api = useApi();
  const [params, setParams] = useSearchParams();
  const requested = params.get('layer');
  const layerType: LayerType = requested === 'group' || requested === 'user' ? requested : 'org';
  const groups = useLoadMore('policies-groups', (cursor) =>
    api.listGroups({ limit: SUBJECT_PAGE, ...(cursor === undefined ? {} : { cursor }) }),
  );
  const users = useLoadMore('policies-users', (cursor) =>
    api.listUsers({ limit: SUBJECT_PAGE, ...(cursor === undefined ? {} : { cursor }) }),
  );
  const groupItems = groups.items;
  const userItems = users.items;
  const groupId = nonEmpty(params.get('group')) ?? groupItems[0]?.id;
  const userId = nonEmpty(params.get('user')) ?? userItems[0]?.id;

  const target: PolicyTarget | null =
    layerType === 'org'
      ? { type: 'org' }
      : layerType === 'group'
        ? groupId === undefined
          ? null
          : { type: 'group', id: groupId }
        : userId === undefined
          ? null
          : { type: 'user', id: userId };

  const layer = useResource(`policy|${target?.type ?? 'none'}|${target?.id ?? ''}`, async () =>
    target === null ? null : api.getPolicy(target),
  );

  const update = (changes: Record<string, string>): void => {
    const next = new URLSearchParams(params);
    for (const [key, value] of Object.entries(changes)) {
      next.set(key, value);
    }
    setParams(next, { replace: true });
  };

  const layerData = layer.data;
  const selectedUser = userItems.find((user) => user.id === userId);
  const selectedGroup = groupItems.find((group) => group.id === groupId);
  const layerName =
    layerData !== null && layerData.scope.type !== 'org' && layerData.scope.id === target?.id
      ? layerData.scope.name
      : null;
  const subjectName =
    layerType === 'group'
      ? (selectedGroup?.name ?? layerName)
      : layerType === 'user'
        ? (selectedUser?.display_name ?? layerName)
        : null;
  const subjects = layerType === 'user' ? users : groups;

  return (
    <>
      <PageHead
        title={t('console.policies.title')}
        description={t('console.policies.description')}
      />
      <Banner
        tone="info"
        icon="shield"
        title={t('console.policies.enforce.title')}
        className="mb-4"
      >
        <span>{t('console.policies.enforce.body')}</span>
      </Banner>
      <div className="policy-layers" role="group" aria-label={t('console.policies.layer')}>
        <LayerTabs
          label={t('console.policies.layer')}
          value={layerType}
          onValueChange={(value) => {
            update({ layer: value });
          }}
          options={[
            { value: 'org', label: t('console.policies.layer.org') },
            { value: 'group', label: t('console.policies.layer.group') },
            { value: 'user', label: t('console.policies.layer.user') },
          ]}
        />
        <Select
          label={t('console.policies.select_group')}
          hideLabel
          className="select-auto"
          disabled={layerType !== 'group'}
          value={groupId ?? ''}
          onChange={(event) => {
            update({ group: event.target.value });
          }}
          options={withSelected(
            groupItems.map((group) => ({ value: group.id, label: group.name })),
            groupId,
            layerType === 'group' ? layerName : null,
          )}
        />
        <Select
          label={t('console.policies.select_user')}
          hideLabel
          className="select-auto"
          disabled={layerType !== 'user'}
          value={userId ?? ''}
          onChange={(event) => {
            update({ user: event.target.value });
          }}
          options={withSelected(
            userItems.map((user) => ({ value: user.id, label: user.display_name })),
            userId,
            layerType === 'user' ? layerName : null,
          )}
        />
        {layerType !== 'org' && subjects.hasMore ? (
          <Button size="sm" busy={subjects.loadingMore} onClick={subjects.loadMore}>
            {layerType === 'user'
              ? t('console.policies.load_more_users')
              : t('console.policies.load_more_groups')}
          </Button>
        ) : null}
      </div>
      {subjects.moreError === null ? null : (
        <ErrorBanner
          error={subjects.moreError}
          title={
            layerType === 'user'
              ? t('console.policies.load_more_users')
              : t('console.policies.load_more_groups')
          }
          className="mb-4"
        />
      )}
      {layerType === 'user' && selectedUser !== undefined ? (
        <p className="hint mb-4">
          {t('console.policies.user.effective', {
            name: selectedUser.display_name,
            layers: userLayersText(selectedUser),
          })}
        </p>
      ) : null}
      {target === null && groups.status === 'success' && users.status === 'success' ? (
        <EmptyState
          icon={layerType === 'group' ? 'users' : 'user'}
          title={
            layerType === 'group' ? t('console.groups.empty.title') : t('console.users.empty.title')
          }
          body={
            layerType === 'group' ? t('console.groups.empty.body') : t('console.users.empty.body')
          }
        />
      ) : layerData !== null && target !== null ? (
        <PolicyEditor
          key={`${target.type}|${target.id ?? ''}|${layerData.etag}`}
          target={target}
          layerType={layerType}
          layer={layerData}
          emptyName={subjectName}
          onSaved={layer.reload}
        />
      ) : layer.status === 'error' || groups.status === 'error' || users.status === 'error' ? (
        <ErrorState
          title={t('console.policies.error.title')}
          error={layer.error ?? groups.error ?? users.error}
          onRetry={() => {
            layer.reload();
            groups.reload();
            users.reload();
          }}
        />
      ) : (
        <CardSkeleton label={t('console.policies.loading')} />
      )}
    </>
  );
}
