import { Component, ElementRef, ViewChild } from '@angular/core';
import { DomSanitizer, SafeHtml } from '@angular/platform-browser';

@Component({
  selector: 'app-profile',
  template: '<div #box></div>',
})
export class ProfileComponent {
  @ViewChild('box', { static: true }) box!: ElementRef<HTMLElement>;

  constructor(private readonly sanitizer: DomSanitizer) {}

  render(htmlFromQuery: string, raw: string): { trusted: SafeHtml; run: unknown } {
    // Fixture: DOM XSS sinks (DUY-NG-001) and dynamic code execution (DUY-NG-004).
    const trusted = this.sanitizer.bypassSecurityTrustHtml(htmlFromQuery);
    this.box.nativeElement.innerHTML = raw;
    const run = eval(raw);
    return { trusted, run };
  }
}
