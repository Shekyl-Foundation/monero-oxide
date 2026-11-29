use core::ops::Div;
use alloc::{boxed::Box, vec, vec::Vec};

use subtle::{Choice, ConditionallySelectable, CtOption};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};
use ff::{PrimeField, BatchInverter};

use crate::{
  DivisorCurve,
  barycentric::{EvaluationDomain, Interpolator},
};

/// The evaluations of a polynomial at each point of an [`EvaluationDomain`], in its order.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub(super) struct Evals<F: PrimeField + Zeroize> {
  evals: Box<[F]>,
  degree: usize,
}

impl<F: PrimeField + Zeroize> Evals<F> {
  fn len(&self) -> usize {
    self.evals.len()
  }

  /// The evaluations of `coeff * x + constant`.
  fn from_degree_1(coeff: F, constant: F, domain: &EvaluationDomain<F>) -> Self {
    let evals = domain.points().iter().map(|point| (coeff * point) + constant).collect();
    Self { evals, degree: 1 }
  }

  fn from_degree_0(constant: F, domain: &EvaluationDomain<F>) -> Self {
    let evals = vec![constant; domain.points().len()].into_boxed_slice();
    Evals { evals, degree: 0 }
  }
}

/// The `x` coordinate of a point a merge removes from a divisor, if that point isn't the identity.
///
/// The presence is held as the field element `1` or `0`, for the removal to be arithmetic.
#[derive(Clone, Copy, Zeroize)]
pub(super) struct Removed<F: PrimeField + Zeroize> {
  x: F,
  present: F,
}

impl<F: PrimeField + Zeroize> Removed<F> {
  pub(super) fn new(x: CtOption<F>) -> Self {
    let present = F::from(u64::from(x.is_some().unwrap_u8()));
    Self { x: x.unwrap_or(F::ZERO), present }
  }

  /// `point - x` if there is a point to remove, else `1`.
  ///
  /// `point - x` is never zero for a `point` of the domain a curve's interpolator is over, as
  /// `x` is the `x` coordinate of a point on the curve and no `point` of that domain is.
  fn factor(&self, point: F) -> F {
    ((point - self.x) * self.present) + (F::ONE - self.present)
  }
}

#[allow(clippy::struct_field_names)]
#[derive(Clone, Copy, Zeroize)]
pub(super) struct SmallDivisor<F: PrimeField + Zeroize> {
  x_coefficient: F,
  zero_coefficient: F,
  y_coefficient: F,
}

impl<F> ConditionallySelectable for SmallDivisor<F>
where
  F: PrimeField + Zeroize + ConditionallySelectable,
{
  fn conditional_select(a: &Self, b: &Self, choice: Choice) -> Self {
    let x_coefficient = <_>::conditional_select(&a.x_coefficient, &b.x_coefficient, choice);
    let zero_coefficient =
      <_>::conditional_select(&a.zero_coefficient, &b.zero_coefficient, choice);
    let y_coefficient = <_>::conditional_select(&a.y_coefficient, &b.y_coefficient, choice);
    SmallDivisor { x_coefficient, zero_coefficient, y_coefficient }
  }
}

impl<F: PrimeField + Zeroize> SmallDivisor<F> {
  pub(super) fn new(x_coefficient: F, zero_coefficient: F, y_coefficient: F) -> Self {
    Self { x_coefficient, zero_coefficient, y_coefficient }
  }
}

/// Degrees `(A, B)` of the line through two points: `A` is linear, `B` is a constant.
const LINE_DEGREES: (usize, usize) = (1, 0);

/// Degree of `(x - x_1)(x - x_2)`, the two points one merge removes.
const REMOVED_POINT_PAIR_DEGREE: usize = 2;

/// Degrees of `A` and `B` after multiplying two divisors and reducing by the curve equation.
///
/// `f1 * f2 = A1 A2 + (x^3 + a x + b) B1 B2 - y (A1 B2 + A2 B1)`, so
/// `deg(A) = max(A1 + A2, 3 + B1 + B2)` and `deg(B) = max(A1 + B2, A2 + B1)`.
pub(crate) fn degrees_after_mul(
  (a1, b1): (usize, usize),
  (a2, b2): (usize, usize),
) -> (usize, usize) {
  ((a1 + a2).max(3 + b1 + b2), (a1 + b2).max(a2 + b1))
}

/// Degrees after one merge: multiply the two divisors, multiply by the line, divide out the pair.
pub(crate) fn degrees_after_merge(left: (usize, usize), right: (usize, usize)) -> (usize, usize) {
  let with_line = degrees_after_mul(degrees_after_mul(left, right), LINE_DEGREES);
  (
    with_line.0.checked_sub(REMOVED_POINT_PAIR_DEGREE).expect("merge degree underflow for A"),
    with_line.1.checked_sub(REMOVED_POINT_PAIR_DEGREE).expect("merge degree underflow for B"),
  )
}

/// Stored `(degree of A, degree of B)` after the same pairing `new_divisor` uses.
///
/// `point_count` lines start at [`LINE_DEGREES`], grouped by `ceil(point_count / 2)`.
/// Each round carries the odd divisor and merges the rest from the end. For every
/// count from 2 up, this is `(ceil(point_count / 2), ceil(point_count / 2) - 1)`.
/// The test of that closed form is what notices a change to the recurrence.
pub(crate) fn stored_divisor_degree(point_count: usize) -> (usize, usize) {
  let mut degrees = vec![LINE_DEGREES; point_count.div_ceil(2)];
  if degrees.is_empty() {
    return (0, 0);
  }
  while degrees.len() > 1 {
    let mut next = Vec::with_capacity(degrees.len().div_ceil(2));
    if degrees.len() % 2 == 1 {
      next.push(degrees.pop().expect("the odd divisor was just counted"));
    }
    while let Some(left) = degrees.pop() {
      let right = degrees.pop().expect("divisors are paired");
      next.push(degrees_after_merge(left, right));
    }
    degrees = next;
  }
  degrees.pop().expect("a non-empty divisor list has its last degree")
}

/// A function `f(x, y) = A(x) - yB(x)`.
///
/// `A` and `B` are represented as a sufficient amount of evaluations from them to perform
/// interpolation and recover them.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub(super) struct Divisor<F: PrimeField + Zeroize> {
  a: Evals<F>,
  b: Evals<F>,
}

impl<F: PrimeField + Zeroize> Div<Evals<F>> for Divisor<F> {
  type Output = Self;

  fn div(mut self, mut rhs: Evals<F>) -> Self::Output {
    debug_assert_eq!(self.a.len(), self.b.len());
    debug_assert_eq!(self.a.len(), rhs.len());

    // Batch inversion leaves a zero as zero, which would silently yield a wrong quotient
    debug_assert!(rhs.evals.iter().all(|denom| !bool::from(denom.is_zero())));
    {
      let mut scratch = Zeroizing::new(vec![F::ZERO; rhs.len()]);
      BatchInverter::invert_with_external_scratch(&mut rhs.evals, &mut scratch);
    }
    for ((a, b), denom) in self.a.evals.iter_mut().zip(self.b.evals.iter_mut()).zip(&rhs.evals) {
      *a *= denom;
      *b *= denom;
    }
    assert!(
      self.a.degree >= rhs.degree,
      "Divisor::div underflow: self.a.degree ({}) < rhs.degree ({})",
      self.a.degree,
      rhs.degree
    );
    assert!(
      self.b.degree >= rhs.degree,
      "Divisor::div underflow: self.b.degree ({}) < rhs.degree ({})",
      self.b.degree,
      rhs.degree
    );
    self.a.degree -= rhs.degree;
    self.b.degree -= rhs.degree;
    self
  }
}

impl<F: PrimeField + Zeroize> Divisor<F> {
  /// The evaluations of `x^3 + a x + b`.
  pub(super) fn compute_modulus(a: F, b: F, domain: &EvaluationDomain<F>) -> Evals<F> {
    let evals = domain.points().iter().map(|x| ((x.square() + a) * x) + b).collect();
    Evals { evals, degree: 3 }
  }

  pub(super) fn from_small(small: SmallDivisor<F>, domain: &EvaluationDomain<F>) -> Self {
    let SmallDivisor { x_coefficient, zero_coefficient, y_coefficient } = small;
    let a = Evals::from_degree_1(x_coefficient, zero_coefficient, domain);
    let b = Evals::from_degree_0(y_coefficient, domain);
    debug_assert_eq!((a.degree, b.degree), LINE_DEGREES);
    Self { a, b }
  }

  fn ab(&self, i: usize) -> (F, F) {
    let a = self.a.evals[i];
    let b = self.b.evals[i];
    (a, b)
  }

  fn ab_mut(&mut self, i: usize) -> (&mut F, &mut F) {
    let a = &mut self.a.evals[i];
    let b = &mut self.b.evals[i];
    (a, b)
  }

  /// The degrees of the A/B polynomials after the multiplication of these divisors.
  fn degree_after_multiplication(
    &self,
    other_a_degree: usize,
    other_b_degree: usize,
  ) -> (usize, usize) {
    degrees_after_mul((self.a.degree, self.b.degree), (other_a_degree, other_b_degree))
  }

  fn mul_mod(mut self, rhs: &Self, modulus: &Evals<F>) -> Self {
    debug_assert_eq!(self.a.len(), rhs.a.len());
    debug_assert_eq!(self.b.len(), rhs.b.len());
    debug_assert_eq!(self.a.len(), self.b.len());

    let len = self.a.len();

    let degree_after_multiplication = self.degree_after_multiplication(rhs.a.degree, rhs.b.degree);
    // f1 * f2 = A1A2 - y(A1B2 + A2B1) + y^2 B1B2
    // f1 * f2 = A1A2 - y(A1B2 + A2B1) + (x^3 + ax + b) B1B2
    // (A1+B1)(A2+B2)
    // A1A2 + A1B2 + B1A2 + B1B2
    for i in 0 .. len {
      let modulus = modulus.evals[i];
      let (a1, b1) = self.ab_mut(i);
      let (a2, b2) = rhs.ab(i);
      let a1a2 = *a1 * a2;
      let b1b2 = *b1 * b2;
      // (A1+B1)(A2+B2)
      let cross = (*a1 + *b1) * (a2 + b2);
      let b = cross - (a1a2 + b1b2);
      let a = a1a2 + (b1b2 * modulus);
      *a1 = a;
      *b1 = b;
    }
    self.a.degree = degree_after_multiplication.0;
    self.b.degree = degree_after_multiplication.1;
    self
  }

  /// Remove 2 points by dividing by `(x - x1) * (x - x2)`.
  fn remove_diff(self, removed: [Removed<F>; 2], domain: &EvaluationDomain<F>) -> Self {
    debug_assert_eq!(self.a.len(), self.b.len());
    debug_assert_eq!(self.a.len(), domain.points().len());

    let [x1, x2] = removed;
    let evals = domain.points().iter().map(|point| x1.factor(*point) * x2.factor(*point)).collect();
    // Both factors are linear when both points are present. A missing point contributes
    // the constant `1` (`Removed::factor`), so this overstates that denominator. The
    // counter stays constant so the degree does not depend on which points were present.
    self / Evals { evals, degree: REMOVED_POINT_PAIR_DEGREE }
  }

  pub(super) fn merge(
    divisors: [Self; 2],
    small: SmallDivisor<F>,
    removed: [Removed<F>; 2],
    modulus: &Evals<F>,
    domain: &EvaluationDomain<F>,
  ) -> Self {
    let [d0, d1] = divisors;
    let line = Self::from_small(small, domain);
    let numerator = d0.mul_mod(&d1, modulus).mul_mod(&line, modulus);
    numerator.remove_diff(removed, domain)
  }

  pub(super) fn interpolate<C: DivisorCurve<FieldElement = F>>(
    &self,
    interpolator: &Interpolator<C>,
  ) -> Option<[Zeroizing<alloc::vec::Vec<F>>; 2]> {
    if self.a.degree.max(self.b.degree) > interpolator.degree() {
      None?;
    }
    let a = interpolator.interpolate(&self.a.evals)?;
    let b = interpolator.interpolate(&self.b.evals)?;
    Some([a, b])
  }
}
