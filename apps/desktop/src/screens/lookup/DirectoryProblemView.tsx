import { Banner, Button, EmptyState } from '../../design';
import { useT } from '../../i18n/react';
import type { TranslationKey } from '../../i18n';
import { useCountdown } from './useCountdown';
import type { DirectoryProblem, DirectoryProblemKind } from './useDirectorySearch';

interface DirectoryProblemViewProps {
  readonly problem: DirectoryProblem;
  readonly onRetry: () => void;
  readonly inline?: boolean | undefined;
}

const TITLES: Readonly<Record<DirectoryProblemKind, TranslationKey>> = {
  'rate-limited': 'app.directory.limited.title',
  unavailable: 'app.directory.unavailable.title',
  failed: 'app.directory.error.title',
};

export function DirectoryProblemView({
  problem,
  onRetry,
  inline = false,
}: DirectoryProblemViewProps) {
  const t = useT();
  const remaining = useCountdown(problem.retryAfterSecs);
  const waiting = remaining !== null && remaining > 0;
  const title = t(TITLES[problem.kind]);
  let body: string;
  if (problem.kind === 'failed') {
    body = t('app.directory.failed.body');
  } else if (waiting) {
    body = t(
      problem.kind === 'rate-limited'
        ? 'app.directory.limited.body'
        : 'app.directory.unavailable.body_wait',
      { seconds: remaining },
    );
  } else {
    body = t(
      problem.kind === 'rate-limited'
        ? 'app.directory.limited.body_ready'
        : 'app.directory.unavailable.body',
    );
  }
  const retry = (
    <Button variant="primary" size={inline ? 'sm' : 'md'} disabled={waiting} onClick={onRetry}>
      {t('app.retry')}
    </Button>
  );
  const announce = (
    <p className="visually-hidden" role="alert">
      {title}
    </p>
  );
  if (inline) {
    return (
      <div className="dir-problem">
        {announce}
        <Banner tone="warning" icon="circle-alert" title={title} actions={retry}>
          {body}
        </Banner>
      </div>
    );
  }
  return (
    <>
      {announce}
      <EmptyState
        error={problem.kind !== 'rate-limited'}
        icon="circle-alert"
        title={title}
        body={body}
        actions={retry}
      />
    </>
  );
}
