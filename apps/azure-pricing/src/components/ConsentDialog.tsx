import { ConsentChoice, ConsentRequest } from '../types';

interface ConsentDialogProps {
  request: ConsentRequest | null;
  onAnswer: (choice: ConsentChoice) => void;
}

/** Asked before design data goes to a cloud AI provider (decision 17). */
export function ConsentDialog({ request, onAnswer }: ConsentDialogProps) {
  if (!request) return null;
  return (
    <>
      <div className="modal-backdrop fade show" />
      <div
        className="modal modal-blur fade show d-block"
        role="dialog"
        aria-modal="true"
        aria-labelledby="consentTitle"
        onKeyDown={(e) => e.key === 'Escape' && onAnswer('cancel')}
      >
        <div className="modal-dialog modal-dialog-centered" role="document">
          <div className="modal-content">
            <div className="modal-status bg-warning" />
            <div className="modal-body">
              <h3 id="consentTitle" className="mb-2">
                Send to {request.providerLabel}?
              </h3>
              <div className="mb-3">{request.purpose}</div>
              <div className="text-muted small">
                The model only reads the text to list resources or give advice. Prices, totals and the Bicep files are
                always worked out on this PC. Your answer applies to {request.providerLabel} only.
              </div>
            </div>
            <div className="modal-footer d-flex flex-wrap gap-2">
              <button className="btn btn-primary" type="button" autoFocus onClick={() => onAnswer('once')}>
                Allow this time
              </button>
              <button className="btn" type="button" onClick={() => onAnswer('always')}>
                Always allow
              </button>
              <button className="btn" type="button" onClick={() => onAnswer('cancel')}>
                Not this time
              </button>
              <button className="btn btn-ghost-danger" type="button" onClick={() => onAnswer('never')}>
                Never
              </button>
            </div>
          </div>
        </div>
      </div>
    </>
  );
}
