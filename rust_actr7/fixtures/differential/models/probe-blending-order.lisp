(clear-all)

(require-extra "blending")

(define-model probe-blending-order
  (sgp :seed (1 1) :v nil :blt t :esc t :ans .25 :rt 4)

  (chunk-type goal state result)
  (chunk-type target key value)

  (add-dm
    (start isa goal state start)
    (key-1 isa chunk)
    (b1 isa target key key-1 value 1)
    (b2 isa target key key-1 value 2)
    (b3 isa target key key-1 value 3))

  (set-base-levels (b1 5) (b2 5) (b3 5))

  (goal-focus start)

  (p blend-start
    =goal>
      isa goal
      state start
    ?blending>
      state free
      buffer empty
    ==>
    +blending>
      isa target
      key key-1
    =goal>
      state blend)

  (p blend-done
    =goal>
      isa goal
      state blend
    =blending>
      isa target
      value =value
    ==>
    =goal>
      state done
      result =value))
