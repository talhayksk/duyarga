import { Component } from '@angular/core';

@Component({
  selector: 'app-safe',
  template: '<p>{{ title }}</p>',
})
export class SafeComponent {
  title = 'Siparis';

  format(value: string): string {
    return value.trim();
  }

  parse(json: string): unknown {
    return JSON.parse(json);
  }
}
