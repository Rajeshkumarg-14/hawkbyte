import { Component, type ErrorInfo, type ReactNode } from 'react';
import { Icon } from './Icon.tsx';

interface Props {
  children: ReactNode;
}

interface State {
  failed: boolean;
}

/** Catches a crash while drawing one screen, so the rest of the app (navigation, other screens)
 *  keeps working and the user gets a way forward instead of a blank window. */
export class ErrorBoundary extends Component<Props, State> {
  override state: State = { failed: false };

  static getDerivedStateFromError(): State {
    return { failed: true };
  }

  override componentDidCatch(error: Error, info: ErrorInfo): void {
    // Names the failure only; never logs data from the screen.
    console.error('Hawkbyte UI error:', error.name, (info.componentStack ?? '').slice(0, 160));
  }

  override render(): ReactNode {
    if (!this.state.failed) return this.props.children;
    return (
      <div className="state state-error" role="alert">
        <span className="state-icon"><Icon name="alert" size={24} /></span>
        <strong>This screen hit a problem</strong>
        <span>Your data is safe. You can try this screen again, or reload the window.</span>
        <div className="row">
          <button type="button" className="btn primary" onClick={() => this.setState({ failed: false })}>Try again</button>
          <button type="button" className="btn" onClick={() => window.location.reload()}>Reload window</button>
        </div>
      </div>
    );
  }
}
