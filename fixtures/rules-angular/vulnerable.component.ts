import { HttpClient } from '@angular/common/http';
import { Component } from '@angular/core';

/** Fixture for #04: positives for DUY-NG-003 (SSRF) and DUY-NG-005 (insecure storage). */
@Component({
  selector: 'app-vulnerable',
  template: '',
})
export class VulnerableComponent {
  constructor(private readonly http: HttpClient) {}

  // DUY-NG-003: HttpClient URL built from a variable / template interpolation.
  load(userSuppliedPath: string) {
    return this.http.get(userSuppliedPath);
  }

  loadByTemplate(id: string) {
    return this.http.get(`/api/orders/${id}`);
  }

  // DUY-NG-005: auth token written to localStorage under a sensitive key.
  remember(token: string) {
    localStorage.setItem('auth_token', token);
  }
}
