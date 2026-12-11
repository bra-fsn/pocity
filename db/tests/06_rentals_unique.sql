-- Rolled back by make test-db-sql.
-- A plot unit has one non-ended rental. Ended rows can repeat.

do $t$
declare
  first_id uuid := '00000000-0000-7000-8000-0000000000d1';
  second_id uuid := '00000000-0000-7000-8000-0000000000d2';
  third_id uuid := '00000000-0000-7000-8000-0000000000d3';
  other_unit uuid := '00000000-0000-7000-8000-0000000000d4';
begin
  insert into game.rentals (
    rental_id, plot_id, city_id, rent_per_day, area_m2, status, unit_no
  ) values (
    first_id, 'w9001', 37244, 1500, 42.0, 'listed', 1
  );

  insert into game.rentals (
    rental_id, plot_id, city_id, rent_per_day, area_m2, status, unit_no
  ) values (
    other_unit, 'w9001', 37244, 1500, 42.0, 'listed', 2
  );

  begin
    insert into game.rentals (
      rental_id, plot_id, city_id, rent_per_day, area_m2, status, unit_no
    ) values (
      second_id, 'w9001', 37244, 1600, 42.0, 'occupied', 1
    );
    raise exception 'rentals: second active unit was accepted';
  exception
    when unique_violation then
      null;
  end;

  update game.rentals set status = 'ended' where rental_id = first_id;

  insert into game.rentals (
    rental_id, plot_id, city_id, rent_per_day, area_m2, status, unit_no
  ) values (
    second_id, 'w9001', 37244, 1600, 42.0, 'listed', 1
  );

  update game.rentals set status = 'ended' where rental_id = second_id;

  insert into game.rentals (
    rental_id, plot_id, city_id, rent_per_day, area_m2, status, unit_no
  ) values (
    third_id, 'w9001', 37244, 1600, 42.0, 'ended', 1
  );
end
$t$;
